//! `h2 sandbox explain`: the role ladder's steps for a sandbox or a mix
//! (docs/dev/cross-game-data.md, `workspace::facets`).
//!
//! It reads every `*.sandbox.yaml` under the content folder's
//! `<package>/sandboxes/`, resolves them against a tag store (`--store`)
//! or, without one, as if the store held every tag they name, and prints
//! for each object the ladder resolves its facet, rung, role and donor,
//! the gaps a build would fail on, and the facets still given by an axis's
//! own tables. It exits non-zero when there is a gap.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cli_help::Help;
use tags::repo::TagKey;
use vfs::level_map::{Mix, NATIVE};
use workspace::facets;
use workspace::sandbox::{Sandbox, Store, resolve};

pub(crate) static HELP: Help = Help {
    name: "h2 sandbox",
    usage: &["h2 sandbox explain TARGET [--content <DIR>] [--store <DIR>] [--campaign]"],
    summary: "Print the role ladder of a sandbox or a mix, and the gaps a level build would fail on.",
    commands: &[("explain TARGET", "TARGET is a sandbox id, `native`, or a mix (mix:hud=A,weapons=B,...)")],
    options: &[
        ("--content <DIR>", "the packages whose sandboxes/ hold the files (default: content)"),
        ("--store <DIR>", "resolve against a tag store, dropping rows whose tag it lacks (default: every tag present)"),
        ("--campaign", "explain a campaign build (default: a multiplayer build, the Elite included)"),
    ],
    sections: &[("EXIT STATUS", &[("1", "the ladder has a gap")])],
    examples: &["h2 sandbox explain native", "h2 sandbox explain mix:hud=halo1,weapons=native --campaign"],
    see: &["docs/dev/cross-game-data.md"],
};

/// A store that holds every key: the files explained as written.
struct Every;

impl Store for Every {
    fn has(&self, _: &TagKey) -> bool {
        true
    }
    fn any_under(&self, _: &str) -> bool {
        true
    }
}

pub fn run(args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("explain") => explain(args.collect()),
        Some("-h" | "--help") | None => HELP.exit(),
        Some(other) => Err(HELP.error(format!("unknown sandbox command {other:?}"))),
    }
}

/// The sandbox files under `content`: `<content>/<package>/sandboxes/*.sandbox.yaml`.
fn read_files(content: &Path) -> Result<Vec<Sandbox>> {
    let mut paths = Vec::new();
    for pkg in std::fs::read_dir(content).with_context(|| format!("{}: not a folder", content.display()))? {
        let dir = pkg?.path().join("sandboxes");
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries {
            let p = e?.path();
            if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(workspace::sandbox::SUFFIX)) {
                paths.push(p);
            }
        }
    }
    paths.sort();
    if paths.is_empty() {
        bail!("{}: no <package>/sandboxes/*{} here", content.display(), workspace::sandbox::SUFFIX);
    }
    let mut out = Vec::new();
    for p in paths {
        let text = std::fs::read_to_string(&p).with_context(|| p.display().to_string())?;
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        out.push(Sandbox::parse(name, &text).map_err(|e| anyhow::anyhow!("{e}"))?);
    }
    Ok(out)
}

fn explain(args: Vec<String>) -> Result<()> {
    let mut target = None;
    let mut content = PathBuf::from("content");
    let mut store = None;
    let mut campaign = false;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--content" => content = it.next().context("--content needs a folder")?.into(),
            "--store" => store = Some(PathBuf::from(it.next().context("--store needs a folder")?)),
            "--campaign" => campaign = true,
            "-h" | "--help" => HELP.exit(),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ if target.is_some() => return Err(HELP.error("explain takes one sandbox or mix")),
            _ => target = Some(a),
        }
    }
    let target = target.ok_or_else(|| HELP.error("explain needs a sandbox or mix"))?;
    let files = read_files(&content)?;
    let set = match &store {
        Some(dir) => {
            let keys: BTreeSet<TagKey> = tags::repo::TagRepo::open(dir)
                .map_err(|e| anyhow::anyhow!("the store at {}: {e}", dir.display()))?
                .scan()
                .map_err(|e| anyhow::anyhow!("the store at {}: {e}", dir.display()))?
                .into_iter()
                .collect();
            resolve(files, &keys)
        }
        None => resolve(files, &Every),
    };
    let mut set = set.map_err(|e| anyhow::anyhow!("{e}"))?;
    for (file, row, key) in &set.unavailable {
        eprintln!("{file}: {row}: {key} is not in the store; the row is dropped");
    }
    let native = set
        .sandboxes
        .iter()
        .find(|s| s.prefix.is_empty())
        .map(|s| s.id.clone())
        .unwrap_or_default();
    let id = if Mix::is_mix(&target) {
        let m = Mix::parse(&target).map_err(|e| anyhow::anyhow!("{e}"))?;
        let one = |id: &str| if id == NATIVE { native.clone() } else { id.to_owned() };
        let m = Mix {
            hud: one(&m.hud),
            weapons: one(&m.weapons),
            vehicles: one(&m.vehicles),
            bipeds: one(&m.bipeds),
            gameplay: one(&m.gameplay),
            campaign: one(&m.campaign),
            characters: one(&m.characters),
        };
        let m = if campaign { m.for_campaign() } else { m.for_multiplayer() };
        set.add_mix(&m).map_err(|e| anyhow::anyhow!("{e}"))?;
        m.single().map(str::to_owned).unwrap_or_else(|| m.id())
    } else if target == NATIVE {
        native
    } else {
        target
    };
    let report = facets::explain(&set, &id, !campaign).map_err(|e| anyhow::anyhow!("{e}"))?;
    print!("{report}");
    if !report.gaps.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}
