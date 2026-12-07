//! `h2 lab buildtime`: Rust edit-loop build times on the lab host
//! (docs/apps/cli/lab.md, "Build-time benchmarks"). This file holds what
//! needs no host: the command line, the cases and their edits, the result
//! rows. `host/buildtime.rs` runs the builds.

use std::path::PathBuf;

use anyhow::{Context, Result, bail, ensure};
use cli_help::Help;

use super::proto::{self, BtArm, BtCase, BuildtimeReq};

pub(crate) static HELP_BUILDTIME: Help = Help {
    name: "h2 lab buildtime",
    usage: &["h2 lab buildtime --name <TEXT> (--branch <NAME> | --rev <REV>)... [OPTIONS]"],
    summary: "Time Rust edit-loop builds on the host, one arm per revision.",
    commands: &[],
    options: &[
        ("--name <TEXT>", "the job's label (required)"),
        ("--branch <NAME>", "an arm built from this branch, synced first (repeatable)"),
        ("--rev <REV>", "an arm built from this commit, which the host has (repeatable)"),
        ("--profile <P>", "the cargo profile (default: play)"),
        ("--case <NAME:FILE[;FILE]:ANCHOR>", "a one-line edit after ANCHOR in the first FILE that exists, then a timed build (repeatable)"),
        ("--note <TEXT>", "a note kept in the run's metadata"),
        ("--no-sync", "use the host's last synced lab/<branch> without syncing"),
        ("--wait", "wait, fetch the run and print buildtime.tsv"),
        ("--to <DIR>", "with --wait, where to fetch (default: $RUSH_KEEP/lab, else ./lab)"),
    ],
    sections: &[
        (
            "EACH ARM",
            &[
                ("settle", "switch to the commit and build, untimed"),
                ("no-op", "a timed build with nothing changed"),
                ("case", "per --case: edit, timed build, restore, settle"),
            ],
        ),
        ("CONNECTION", crate::client::CONNECT),
    ],
    examples: &[
        "h2 lab buildtime --host mac --name base --branch master --branch lane/x --wait",
        "h2 lab buildtime --host mac --name edit --rev abc1234 --case engine:crates/engine/src/lib.rs:fn main --wait",
    ],
    see: &["docs/apps/cli/lab.md"],
};

/// The result table a job writes into its run directory.
pub const TSV: &str = "buildtime.tsv";
pub const TSV_HEADER: &str = "label\tcase\tprofile\tseconds\texit\tload1\tcrates";

/// The profile a job builds with unless `--profile` says otherwise.
pub const DEFAULT_PROFILE: &str = "play";

/// A revision `--branch` or `--rev` named, before the client resolves it.
#[derive(Clone, Debug, PartialEq)]
pub enum RevArg {
    Branch(String),
    Rev(String),
}

impl RevArg {
    /// The name the revision's files get: the branch or rev as given, with
    /// anything a path component can't hold turned into `-`.
    pub fn label(&self) -> String {
        let (RevArg::Branch(s) | RevArg::Rev(s)) = self;
        let mut label: String = s
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') { c } else { '-' })
            .collect();
        while label.starts_with(['.', '-']) {
            label.remove(0);
        }
        label.chars().take(64).collect()
    }
}

/// What `h2 lab buildtime` was given, before its revisions are resolved.
#[derive(Debug)]
pub struct Parsed {
    /// Everything but the arms' `rev`s.
    pub req: BuildtimeReq,
    pub revs: Vec<RevArg>,
    pub no_sync: bool,
    pub wait: bool,
    pub to: Option<PathBuf>,
}

/// The flags of `h2 lab buildtime` (`--host` is the client's).
pub fn parse_args(args: Vec<String>) -> Result<Parsed> {
    let mut req = BuildtimeReq {
        profile: DEFAULT_PROFILE.into(),
        ..BuildtimeReq::default()
    };
    let mut revs = Vec::new();
    let mut no_sync = false;
    let mut wait = false;
    let mut to = None;
    let mut name = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--name" => name = Some(proto::job_name(&val()?)?.to_owned()),
            "--branch" => revs.push(RevArg::Branch(val()?)),
            "--rev" => revs.push(RevArg::Rev(val()?)),
            "--profile" => req.profile = val()?,
            "--case" => req.cases.push(parse_case(&val()?)?),
            "--note" => req.note = Some(val()?),
            "--no-sync" => no_sync = true,
            "--wait" => wait = true,
            "--to" => to = Some(PathBuf::from(val()?)),
            _ => return Err(HELP_BUILDTIME.unknown(&a)),
        }
    }
    if revs.is_empty() {
        return Err(HELP_BUILDTIME.error("give at least one --branch or --rev"));
    }
    ensure!(
        to.is_none() || wait,
        "--to goes with --wait (else `h2 lab fetch <id> --to DIR`)"
    );
    req.name = name.context("h2 lab buildtime needs --name TEXT")?;
    for rev in &revs {
        req.arms.push(BtArm {
            label: rev.label(),
            rev: String::new(),
        });
    }
    Ok(Parsed { req, revs, no_sync, wait, to })
}

/// `NAME:FILE[;FILE]...:ANCHOR`. The anchor is the rest of the argument, so
/// it may hold `:` (`std::path::Path`).
pub fn parse_case(spec: &str) -> Result<BtCase> {
    let mut parts = spec.splitn(3, ':');
    let (Some(name), Some(files), Some(anchor)) = (parts.next(), parts.next(), parts.next())
    else {
        bail!("--case needs NAME:FILE[;FILE]...:ANCHOR, not {spec:?}");
    };
    let files: Vec<String> = files
        .split(';')
        .filter(|f| !f.is_empty())
        .map(str::to_owned)
        .collect();
    ensure!(!files.is_empty(), "--case {name}: no file");
    ensure!(!anchor.is_empty(), "--case {name}: no anchor");
    Ok(BtCase {
        name: name.to_owned(),
        files,
        anchor: anchor.to_owned(),
    })
}

/// The edit a case makes: `text` with `    std::hint::black_box(<n>u64);` on
/// the line after the first line that holds `anchor`. The line is new for
/// every `n`, so each timed build sees a changed function body.
pub fn insert_after_anchor(text: &str, anchor: &str, n: u64) -> Result<String> {
    let at = text
        .find(anchor)
        .with_context(|| format!("anchor {anchor:?} is not in the file"))?
        + anchor.len();
    let line_end = text[at..].find('\n').map(|i| at + i + 1);
    let edit = format!("    std::hint::black_box({n}u64);\n");
    Ok(match line_end {
        Some(end) => format!("{}{edit}{}", &text[..end], &text[end..]),
        // The anchor is on the file's last line, which has no newline.
        None => format!("{text}\n{edit}"),
    })
}

/// One result row, without its newline. Free text can't split the row.
pub fn tsv_row(
    label: &str,
    case: &str,
    profile: &str,
    seconds: f64,
    exit: i32,
    load1: f64,
    crates: &[String],
) -> String {
    let cell = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    format!(
        "{}\t{}\t{}\t{seconds:.1}\t{exit}\t{load1:.2}\t{}",
        cell(label),
        cell(case),
        cell(profile),
        cell(&crates.join(","))
    )
}

/// The crates Cargo says it compiled, sorted, each once.
pub fn compiled_crates(cargo_output: &str) -> Vec<String> {
    let mut names: Vec<String> = cargo_output
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix("Compiling "))
        .filter_map(|rest| rest.split_whitespace().next())
        .map(str::to_owned)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The table without its crates column, for the job's summary lines.
pub fn summary_lines(tsv: &str) -> Vec<String> {
    tsv.lines()
        .map(|l| l.split('\t').take(6).collect::<Vec<_>>().join("\t"))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        // --host and --socket are read by client.rs (`remote`).
        cli_help::assert_help_documented!(super::HELP_BUILDTIME, &["--host", "--socket"]);
    }

    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn arguments_collect_revisions_cases_and_options() {
        let p = parse_args(args(&[
            "--name",
            "edit loop",
            "--branch",
            "feature/x",
            "--rev",
            "abc1234",
            "--profile",
            "release",
            "--case",
            "xr:a/x.rs;b/x.rs:fn m() {",
            "--no-sync",
            "--wait",
            "--to",
            "out",
        ]))
        .unwrap();
        assert_eq!(p.req.name, "edit loop");
        assert_eq!(p.req.profile, "release");
        assert_eq!(
            p.revs,
            [RevArg::Branch("feature/x".into()), RevArg::Rev("abc1234".into())]
        );
        let labels: Vec<_> = p.req.arms.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["feature-x", "abc1234"]);
        assert_eq!(p.req.cases[0].files, ["a/x.rs", "b/x.rs"]);
        assert!(p.no_sync && p.wait);
        assert_eq!(p.to, Some(PathBuf::from("out")));
    }

    #[test]
    fn the_profile_defaults_to_play() {
        let p = parse_args(args(&["--name", "n", "--rev", "abc"])).unwrap();
        assert_eq!(p.req.profile, "play");
        assert!(p.req.cases.is_empty() && !p.wait);
    }

    #[test]
    fn arguments_refuse_what_cannot_run() {
        let err = |a: &[&str]| parse_args(args(a)).unwrap_err().to_string();
        assert!(err(&["--name", "n"]).contains("at least one --branch or --rev"));
        assert!(err(&["--rev", "abc"]).contains("--name"));
        assert!(err(&["--name", "n", "--rev", "a", "--to", "d"]).contains("--wait"));
        assert!(err(&["--name", "n", "--rev"]).contains("needs a value"));
        assert!(err(&["--name", "n", "--rev", "a", "--wat"]).contains("unknown option `--wat`"));
        assert!(err(&["--name", "n", "--rev", "a", "--case", "xr:file.rs"]).contains("NAME:FILE"));
    }

    #[test]
    fn a_case_keeps_colons_in_its_anchor_and_lists_alternative_files() {
        let c = parse_case("perf:crates/a.rs;crates/b.rs:fn f() -> std::io::Result<()> {").unwrap();
        assert_eq!(c.name, "perf");
        assert_eq!(c.files, ["crates/a.rs", "crates/b.rs"]);
        assert_eq!(c.anchor, "fn f() -> std::io::Result<()> {");
        assert!(parse_case("perf::fn f() {").is_err());
        assert!(parse_case("perf:a.rs:").is_err());
        assert!(parse_case("perf").is_err());
    }

    #[test]
    fn labels_are_path_components() {
        assert_eq!(RevArg::Branch("worktree/a b".into()).label(), "worktree-a-b");
        assert_eq!(RevArg::Rev("-x".into()).label(), "x");
        let p = parse_args(args(&["--name", "n", "--branch", "a/b", "--rev", "c"])).unwrap();
        proto::validate_buildtime(&BuildtimeReq {
            arms: p
                .req
                .arms
                .iter()
                .map(|a| BtArm { label: a.label.clone(), rev: "master".into() })
                .collect(),
            ..p.req
        })
        .unwrap();
    }

    #[test]
    fn the_edit_goes_on_the_line_after_the_anchor() {
        let src = "use x;\nfn f() -> u8 {\n    1\n}\nfn f() -> u8 {\n";
        let out = insert_after_anchor(src, "fn f() -> u8 {", 42).unwrap();
        assert_eq!(
            out,
            "use x;\nfn f() -> u8 {\n    std::hint::black_box(42u64);\n    1\n}\nfn f() -> u8 {\n"
        );
        // An anchor that is only the start of its line still gets a line of its own.
        let out = insert_after_anchor("fn f(a: u8,\n b: u8) {\n}\n", "fn f(a: u8,", 7).unwrap();
        assert_eq!(out, "fn f(a: u8,\n    std::hint::black_box(7u64);\n b: u8) {\n}\n");
        // The last line without a newline.
        let out = insert_after_anchor("fn f() {", "fn f() {", 1).unwrap();
        assert_eq!(out, "fn f() {\n    std::hint::black_box(1u64);\n");
        let err = insert_after_anchor("nothing", "fn f() {", 1).unwrap_err();
        assert!(err.to_string().contains("not in the file"));
        // The anchor is a fixed string, not a pattern.
        assert!(insert_after_anchor("fn f() {", "fn .() {", 1).is_err());
    }

    #[test]
    fn a_row_has_seven_tab_separated_columns() {
        let row = tsv_row(
            "master",
            "xr",
            "play",
            12.345,
            0,
            1.5,
            &["cli".to_owned(), "game".to_owned()],
        );
        assert_eq!(row, "master\txr\tplay\t12.3\t0\t1.50\tcli,game");
        assert_eq!(row.split('\t').count(), TSV_HEADER.split('\t').count());
        let row = tsv_row("a\tb", "noop", "play", 0.04, 101, 0.0, &[]);
        assert_eq!(row, "a b\tnoop\tplay\t0.0\t101\t0.00\t");
        assert_eq!(row.split('\t').count(), 7);
    }

    #[test]
    fn crates_come_from_cargos_compiling_lines() {
        let out = "   Compiling game v0.1.0 (/lab/src/current/crates/game)\n\
                   warning: unused\n\
                   \x20  Compiling cli v0.1.0 (/lab/src/current/crates/apps/cli)\n\
                   Compiling game v0.1.0 (/x)\n\
                   Finished `play` profile in 3.2s\n";
        assert_eq!(compiled_crates(out), ["cli", "game"]);
        assert!(compiled_crates("    Finished `play` profile\n").is_empty());
    }

    #[test]
    fn the_summary_drops_the_crates_column() {
        let tsv = format!("{TSV_HEADER}\nm\txr\tplay\t1.0\t0\t0.50\tcli,game\n");
        assert_eq!(
            summary_lines(&tsv),
            ["label\tcase\tprofile\tseconds\texit\tload1", "m\txr\tplay\t1.0\t0\t0.50"]
        );
    }
}
