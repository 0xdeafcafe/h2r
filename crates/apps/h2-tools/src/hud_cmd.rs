//! `h2 hud preview` and `h2 hud sheet`: the HUD kit's HUDs drawn offline
//! over the retail player HUD, with the kit's checks (docs/tools/hud-kit/hud-kit.md,
//! "The preview and the checks").
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use cli_help::Help;
use hud_kit::check::{self, Check, Report};
use hud_kit::preview::{self, mode_name, parse_mode};
use hud_kit::{Describe, Source, views};

/// The map the disc source draws from by default (a multiplayer map with
/// the Master Chief's HUD).
pub(crate) const DEFAULT_MAP: &str = "lockout";

pub(crate) static HELP: Help = Help {
    name: "h2 hud",
    usage: &[
        "h2 hud preview list",
        "h2 hud preview HUD --out <DIR> [--state <NAME|all>] [--mode <full|half|quarter|all>] [--map <NAME>] [--disc <ISO>] [--synthetic]",
        "h2 hud sheet --out <DIR> [--map <NAME>] [--disc <ISO>] [--synthetic]",
    ],
    summary: "Draw the HUD kit's HUDs over the retail player HUD at 640x480 and run the kit's checks.",
    commands: &[
        ("preview list", "list the HUDs and their states"),
        ("preview HUD", "write <hud>-<state>-<mode>.png and .json; exit 1 on a glyphs or drawn finding"),
        ("sheet", "write every HUD, state and mode as sheet.png, sheet.json and checks.json; exit 1 on any finding"),
    ],
    options: &[
        ("--out <DIR>", "where to write (required; outside the Git checkout)"),
        ("--map <NAME>", "the map to draw over (default: lockout)"),
        ("--disc <ISO>", "the disc to read (default: $H2_DISC, else disc/*.iso)"),
        ("--synthetic", "draw an invented map with flat boxes and a fixed font instead of the disc"),
    ],
    sections: &[(
        "PREVIEW OPTIONS",
        &[
            ("--state <NAME|all>", "the states to draw (default: all)"),
            ("--mode <full|half|quarter|all>", "the screen modes to draw (default: full)"),
        ],
    )],
    examples: &[
        "h2 hud preview list",
        "h2 hud preview superbounce --state all --mode all --out /tmp/hud",
        "h2 hud preview forge --state holding --synthetic --out /tmp/hud",
        "h2 hud sheet --synthetic --out /tmp/hud",
    ],
    see: &["docs/tools/hud-kit/hud-kit.md"],
};

struct Opts {
    positional: Vec<String>,
    state: Option<String>,
    mode: Option<String>,
    map: String,
    disc: Option<PathBuf>,
    synthetic: bool,
    out: Option<PathBuf>,
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let mut o = Opts {
        positional: Vec::new(),
        state: None,
        mode: None,
        map: DEFAULT_MAP.to_owned(),
        disc: None,
        synthetic: false,
        out: None,
    };
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--state" => o.state = Some(args.next().context("--state needs a name or all")?),
            "--mode" => {
                o.mode = Some(
                    args.next()
                        .context("--mode needs full, half, quarter or all")?,
                )
            }
            "--map" => o.map = args.next().context("--map needs a map name")?,
            "--disc" => {
                o.disc = Some(PathBuf::from(
                    args.next().context("--disc needs an ISO path")?,
                ))
            }
            "--out" => {
                o.out = Some(PathBuf::from(
                    args.next().context("--out needs a directory")?,
                ))
            }
            "--synthetic" => o.synthetic = true,
            "-h" | "--help" => {
                HELP.exit()
            }
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => o.positional.push(a),
        }
    }
    Ok(o)
}

fn source(o: &Opts) -> Result<Source> {
    if o.synthetic {
        return Source::synthetic();
    }
    let disc = o.disc.clone().map(Ok).unwrap_or_else(super::default_disc)?;
    crate::safe_out::protect(&disc);
    Source::disc(&disc, &o.map)
        .with_context(|| format!("reading {} from {}", o.map, disc.display()))
}

fn modes(o: &Opts) -> Result<Vec<hud_kit::Mode>> {
    match o.mode.as_deref() {
        None => Ok(vec![hud_kit::Mode::Full]),
        Some("all") => Ok(hud_kit::Mode::ALL.to_vec()),
        Some(m) => Ok(vec![parse_mode(m).with_context(|| {
            format!("no screen mode {m:?}: full, half, quarter or all")
        })?]),
    }
}

/// The findings of `r` for `state` (all of them for `None`).
fn of_state<'a>(r: &'a Report, state: Option<&'a str>) -> impl Iterator<Item = &'a check::Finding> {
    r.findings
        .iter()
        .filter(move |f| state.is_none() || f.state.is_none() || f.state.as_deref() == state)
}

fn print_report(r: &Report, states: Option<&str>) {
    for n in &r.notes {
        println!("note: {n}");
    }
    for (c, why) in &r.skipped {
        println!("skipped {}: {why}", c.name());
    }
    let shown: Vec<_> = of_state(r, states).collect();
    for f in &shown {
        println!("{f}");
    }
    println!("{} finding(s)", shown.len());
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    let sub = args.next();
    let o = parse(args.collect())?;
    match sub.as_deref() {
        Some("preview") => preview_cmd(o),
        Some("sheet") => sheet_cmd(o),
        Some("-h" | "--help") | None => HELP.exit(),
        Some(other) => Err(HELP.error(format!("unknown hud command {other}"))),
    }
}

fn list() {
    for d in views::previews() {
        let names: Vec<_> = d.states().into_iter().map(|s| s.0).collect();
        println!("{}: {}", d.hud().name, names.join(", "));
    }
}

fn preview_cmd(o: Opts) -> Result<()> {
    let [name] = o.positional.as_slice() else {
        return Err(HELP.error("preview needs `list` or one HUD name"));
    };
    if name == "list" {
        list();
        return Ok(());
    }
    let d: Box<dyn Describe> = views::previews().into_iter().find(|d| d.hud().name == name).with_context(|| {
        let names: Vec<_> = views::previews().iter().map(|d| d.hud().name).collect();
        format!("no HUD {name:?}; one of {names:?}")
    })?;
    let out = o
        .out
        .clone()
        .context("--out DIR is required (outside the Git checkout)")?;
    preview::guard(&out)?;
    let want = o.state.as_deref().filter(|s| *s != "all");
    if let Some(w) = want
        && !d.states().iter().any(|(n, _)| *n == w)
    {
        let names: Vec<_> = d.states().into_iter().map(|s| s.0).collect();
        bail!("no {name} state {w:?}; one of {names:?} or all");
    }
    let modes = modes(&o)?;
    let mut src = source(&o)?;
    let r = check::hud(&mut src, d.as_ref(), &modes)?;
    for s in r.shots.iter().filter(|s| want.is_none_or(|w| s.state == w)) {
        let json = preview::shot_json(s, &src, &r.findings);
        let [png, js] = preview::write(&out, s, &json)?;
        println!(
            "{} {}: {} and {}",
            s.state,
            mode_name(s.mode),
            png.display(),
            js.display()
        );
    }
    print_report(&r, want);
    // A wrong picture fails the preview: a missing glyph draws the font's
    // box, a text with no pixels is not there. The layout checks only
    // print here; the sheet fails on every finding.
    let fatal = of_state(&r, want)
        .filter(|f| matches!(f.check, Check::Glyphs | Check::Drawn))
        .count();
    if fatal > 0 {
        bail!("{fatal} glyphs or drawn finding(s)");
    }
    if !src.synthetic
        && let Some((_, why)) = r.skipped.iter().find(|(c, _)| *c == Check::Glyphs)
    {
        bail!("the glyph check did not run on the disc: {why}");
    }
    Ok(())
}

fn sheet_cmd(o: Opts) -> Result<()> {
    if !o.positional.is_empty() {
        return Err(HELP.error("sheet takes no HUD name"));
    }
    let out = o
        .out
        .clone()
        .context("--out DIR is required (outside the Git checkout)")?;
    preview::guard(&out)?;
    let mut src = source(&o)?;
    let all = views::all();
    let ds: Vec<&dyn Describe> = all.iter().map(|d| d.as_ref()).collect();
    let modes = hud_kit::Mode::ALL;
    let r = check::all(&mut src, &ds, &modes)?;
    for s in &r.shots {
        let json = preview::shot_json(s, &src, &r.findings);
        preview::write(&out, s, &json)?;
    }
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let (sheet, tiles) = preview::sheet(&r.shots, modes.len());
    sheet.write_png(&out.join("sheet.png"))?;
    std::fs::write(out.join("sheet.json"), serde_json::to_vec_pretty(&tiles)?)?;
    std::fs::write(
        out.join("checks.json"),
        serde_json::to_vec_pretty(&r.json())?,
    )?;
    println!(
        "{} pictures and sheet.png in {}",
        r.shots.len(),
        out.display()
    );
    print_report(&r, None);
    if !r.findings.is_empty() {
        bail!("{} finding(s)", r.findings.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}
