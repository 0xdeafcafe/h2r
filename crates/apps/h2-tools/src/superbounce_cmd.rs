//! `h2 superbounce scan`: the bounce slots and forced-crouch ceilings the
//! `superbounce` crate finds in a map's collision (docs/live/superbounce/superbounce.md,
//! "Spots in the geometry"). The superbounce HUD is previewed with
//! `h2 hud preview superbounce` (docs/tools/hud-kit/hud-kit.md).
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use cli_help::Help;
use superbounce::{Kind, Spot};

pub(crate) static HELP: Help = Help {
    name: "h2 superbounce",
    usage: &["h2 superbounce scan MAP [--bsp <N>] [--json] [--near <X,Y,Z[,R]>] [--explain <X,Y,Z[,R]>] [--disc <ISO>]"],
    summary: "Scan a map's collision for superbounce slots and forced-crouch ceilings.",
    commands: &[("scan MAP", "list the spots, best first (a heuristic over the geometry, not a game run)")],
    options: &[
        ("--bsp <N>", "the structure BSP to scan (default 0)"),
        ("--json", "print the spots as a JSON array"),
        ("--near <X,Y,Z[,R]>", "print the collision polygons within R of the point (default R 0.6)"),
        ("--explain <X,Y,Z[,R]>", "print how each filter judged the crouch regions and bounce spots within R (default R 1.0)"),
        ("--disc <ISO>", "the disc to read (default: $H2_DISC, else disc/*.iso)"),
    ],
    sections: &[],
    examples: &["h2 superbounce scan ascension", "h2 superbounce scan ascension --json --bsp 1", "h2 superbounce scan ascension --near 1,2,3,0.6"],
    see: &["docs/live/superbounce/superbounce.md"],
};

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("scan") => {}
        Some("-h" | "--help") | None => HELP.exit(),
        Some(other) => return Err(HELP.error(format!("unknown superbounce command {other}"))),
    }
    let (mut positional, mut disc, mut bsp, mut json) = (Vec::new(), None, 0usize, false);
    let mut near: Option<([f32; 3], f32)> = None;
    let mut explain: Option<([f32; 3], f32)> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--bsp" => {
                bsp = args
                    .next()
                    .context("--bsp needs a BSP index")?
                    .parse()
                    .context("--bsp needs a number")?
            }
            "--json" => json = true,
            "--explain" => {
                explain = Some(parse_point(
                    &args.next().context("--explain needs x,y,z")?,
                    1.0,
                )?)
            }
            "--near" => near = Some(parse_near(&args.next().context("--near needs x,y,z")?)?),
            "--disc" => {
                disc = Some(PathBuf::from(
                    args.next().context("--disc needs an ISO path")?,
                ))
            }
            "-h" | "--help" => {
                HELP.exit()
            }
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => positional.push(a),
        }
    }
    let [name] = positional.as_slice() else {
        return Err(HELP.error("scan needs exactly one MAP"));
    };
    let mut map = crate::maps::load_map(name, disc)?;
    if let Some((at, r)) = near {
        let polys = superbounce::map_polys(&mut map, bsp)
            .with_context(|| format!("reading BSP {bsp} of {name}"))?;
        for p in polys.iter().filter(|p| poly_near(p, at, r)) {
            let verts: Vec<_> = p.verts.iter().map(|&v| v3(v)).collect();
            println!("normal {}  {}", n3(p.normal), verts.join(" "));
        }
        return Ok(());
    }
    if let Some((at, r)) = explain {
        let regions = superbounce::explain_map(&mut map, bsp, at, r)
            .with_context(|| format!("scanning BSP {bsp} of {name}"))?;
        let ctx = superbounce::map_context(&mut map)
            .with_context(|| format!("reading the scenario of {name}"))?;
        println!(
            "{name} BSP {bsp}: {} forced-crouch regions within {r} of {}",
            regions.len(),
            v3(at)
        );
        let lowest = ctx.spawns.iter().map(|p| p[2]).reduce(f32::min);
        println!(
            "  {} starting locations{}; measured priming places: {}",
            ctx.spawns.len(),
            lowest.map_or(String::new(), |z| format!(", the lowest at z {z:.2}")),
            if ctx.proven.is_empty() {
                "none".to_string()
            } else {
                ctx.proven
                    .iter()
                    .map(|p| v3(p.at))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        );
        for (i, region) in regions.iter().enumerate() {
            print!("{}", explain_text(i, region));
        }
        let polys = superbounce::map_polys(&mut map, bsp)
            .with_context(|| format!("reading BSP {bsp} of {name}"))?;
        print!(
            "{}",
            bounce_text(&superbounce::explain_bounces(&polys, at, r), r)
        );
        return Ok(());
    }
    let spots = superbounce::scan_map(&mut map, bsp)
        .with_context(|| format!("scanning BSP {bsp} of {name}"))?;
    if json {
        let rows: Vec<_> = spots.iter().map(to_json).collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    let count = |k| spots.iter().filter(|s| s.kind == k).count();
    println!(
        "{name} BSP {bsp}: {} bounce, {} crouch",
        count(Kind::Bounce),
        count(Kind::Crouch)
    );
    for s in &spots {
        println!("{}", line(s));
    }
    Ok(())
}

/// `x,y,z` or `x,y,z,r`, with `r` defaulting to `default_r`.
fn parse_point(s: &str, default_r: f32) -> Result<([f32; 3], f32)> {
    let n: Vec<f32> = s
        .split(',')
        .map(|t| t.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .context("needs numbers: x,y,z[,r]")?;
    match n.as_slice() {
        [x, y, z] => Ok(([*x, *y, *z], default_r)),
        [x, y, z, r] => Ok(([*x, *y, *z], *r)),
        _ => bail!("needs x,y,z or x,y,z,r"),
    }
}

/// The bounce side of `--explain`: each concave crease near the point as a
/// single-crease candidate, then the bounce spots there.
fn bounce_text(b: &superbounce::BounceExplain, r: f32) -> String {
    let mut out = format!(
        "{} concave creases within {r}, judged as single creases\n",
        b.creases.len()
    );
    for c in &b.creases {
        out += &format!(
            "crease {} to {}, {:.1} degrees: ",
            v3(c.edge[0]),
            v3(c.edge[1]),
            c.dihedral
        );
        out += &match (&c.spot, &c.rejected) {
            (Some(s), _) => format!(
                "a candidate, launch {:.1}, score {:.2}, stand {}\n",
                s.launch,
                s.score,
                v3(s.stand)
            ),
            (None, Some(why)) => format!("none: {why}\n"),
            (None, None) => "none\n".to_string(),
        };
    }
    out += &format!("{} bounce spots within {r}\n", b.spots.len());
    for s in &b.spots {
        out += &format!("  {}\n", line(s));
    }
    out
}

/// One region of `--explain`: what it is, then each filter's finding.
fn explain_text(i: usize, r: &superbounce::CrouchRegion) -> String {
    let mut out = format!(
        "region {i}: {} samples, {} to {}, length {:.2}\n",
        r.samples,
        v3(r.min),
        v3(r.max),
        r.length
    );
    if r.widths.is_empty() {
        out += "  widths: not probed\n";
    }
    for (at, d, w) in &r.widths {
        out += &format!("  width {:.3} at {} out ({}, {})\n", w, v3(*at), d[0], d[1]);
    }
    let reach = if r.reach.is_empty() {
        "not walked"
    } else {
        r.reach.as_str()
    };
    out += &format!(
        "  {}: {reach}\n",
        if r.reachable {
            "reachable"
        } else {
            "not reachable"
        }
    );
    if let Some(s) = &r.spot {
        out += &format!("  spot: {}\n", line(s));
    }
    for v in &r.rules {
        out += &format!(
            "  {}: {}, {}\n",
            v.rule,
            if v.pass { "yes" } else { "no" },
            v.note
        );
    }
    if let Some(by) = r.suppressed_by {
        out += &format!("  suppressed by the spot standing at {}\n", v3(by));
    }
    out += &match (&r.rejected, r.kept) {
        (_, true) => format!("  kept, {}\n", r.status.name()),
        (Some(why), _) => format!("  dropped: {why}\n"),
        (None, false) => "  dropped\n".to_string(),
    };
    out
}

fn parse_near(s: &str) -> Result<([f32; 3], f32)> {
    let n: Vec<f32> = s
        .split(',')
        .map(|t| t.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .context("--near needs numbers: x,y,z[,r]")?;
    match n.as_slice() {
        [x, y, z] => Ok(([*x, *y, *z], 0.6)),
        [x, y, z, r] => Ok(([*x, *y, *z], *r)),
        _ => bail!("--near needs x,y,z or x,y,z,r"),
    }
}

fn poly_near(p: &superbounce::Poly, at: [f32; 3], r: f32) -> bool {
    let d = |v: [f32; 3]| {
        ((v[0] - at[0]).powi(2) + (v[1] - at[1]).powi(2) + (v[2] - at[2]).powi(2)).sqrt()
    };
    if p.verts.is_empty() {
        return false;
    }
    let k = p.verts.len() as f32;
    let c = p.verts.iter().fold([0.0; 3], |a, v| {
        [a[0] + v[0] / k, a[1] + v[1] / k, a[2] + v[2] / k]
    });
    d(c) <= r || p.verts.iter().any(|&v| d(v) <= r)
}

fn n3(n: [f32; 3]) -> String {
    format!("({:.4}, {:.4}, {:.4})", n[0], n[1], n[2])
}

fn kind(k: Kind) -> &'static str {
    match k {
        Kind::Bounce => "bounce",
        Kind::Crouch => "crouch",
    }
}

fn v3(p: [f32; 3]) -> String {
    format!("({:.2}, {:.2}, {:.2})", p[0], p[1], p[2])
}

/// A vertex as the map stores it: every digit the float has.
fn v3_exact(p: [f32; 3]) -> String {
    format!("({}, {}, {})", p[0], p[1], p[2])
}

/// A bounce spot's edge is its collision edge's two vertices, printed to
/// the float; a crouch spot's line to two places.
fn line(s: &Spot) -> String {
    let at = if s.kind == Kind::Bounce { v3_exact } else { v3 };
    let mut out = format!(
        "{:<6} score {:.2}  stand {}  edge {} to {}",
        kind(s.kind),
        s.score,
        v3(s.stand),
        at(s.edge[0]),
        at(s.edge[1]),
    );
    match s.kind {
        Kind::Bounce => {
            out += &format!(
                "  {}{}  {}  launch {:.1}  fall {}  need {}  drift ({:.2}, {:.2})",
                s.shape.name(),
                if s.candidate() { " (candidate)" } else { "" },
                s.status.name(),
                s.launch,
                measured(s.fall, 2),
                measured(s.need, 1),
                s.drift[0],
                s.drift[1]
            );
            if let Some(a) = s.arm {
                out += &format!(
                    "  arm, approached from ({:.2}, {:.2}) of {}",
                    a.from[0],
                    a.from[1],
                    v3(a.pivot)
                );
            }
        }
        Kind::Crouch => {
            out += &format!(
                "  {}  out ({:.2}, {:.2})  lip {}",
                s.status.name(),
                s.out[0],
                s.out[1],
                s.lip.len()
            )
        }
    }
    out
}

/// A measured number, or `unmeasured` for 0: the scan measures no speed
/// and no drop.
fn measured(v: f32, places: usize) -> String {
    if v > 0.0 {
        format!("{v:.places$}")
    } else {
        "unmeasured".into()
    }
}

/// `fall` and `need` are `null` when unmeasured (0), as every scanned
/// spot's are.
fn to_json(s: &Spot) -> serde_json::Value {
    let some = |v: f32| (v > 0.0).then_some(v);
    serde_json::json!({
        "kind": kind(s.kind),
        "edge": s.edge,
        "stand": s.stand,
        "fall": some(s.fall),
        "launch": s.launch,
        "drift": s.drift,
        "score": s.score,
        "need": some(s.need),
        "status": s.status.name(),
        "out": s.out,
        "lip": s.lip.edges(),
        "shape": s.shape.name(),
        "candidate": s.candidate(),
        "arm": s.arm.map(|a| serde_json::json!({
            "pivot": a.pivot,
            "bisector": a.bisector,
            "from": a.from,
        })),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

    use super::*;

    fn spot(kind: Kind) -> Spot {
        Spot {
            kind,
            edge: [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]],
            stand: [-10.62, 3.88, -3.19],
            fall: 0.5,
            launch: 17.85,
            drift: [0.0, 1.0],
            score: 0.75,
            ..Spot::default()
        }
    }

    #[test]
    fn a_bounce_line_has_its_launch_and_a_crouch_line_does_not() {
        let b = line(&spot(Kind::Bounce));
        assert!(b.starts_with("bounce"), "{b}");
        assert!(b.contains("stand (-10.62, 3.88, -3.19)"), "{b}");
        assert!(
            b.contains("launch 17.9") && b.contains("drift (0.00, 1.00)"),
            "{b}"
        );
        // Its fall is measured; its need is not.
        assert!(b.contains("fall 0.50") && b.contains("need unmeasured"), "{b}");
        // The edge to the float, and no band.
        assert!(b.contains("edge (1, 2, 3) to (4, 5, 6)"), "{b}");
        assert!(!b.contains("width") && !b.contains("candidate"), "{b}");
        let c = line(&spot(Kind::Crouch));
        assert!(c.starts_with("crouch") && !c.contains("launch"), "{c}");
        assert!(c.contains("likely") && c.contains("lip 0"), "{c}");
    }

    #[test]
    fn json_names_the_kind_and_keeps_the_numbers() {
        let v = to_json(&spot(Kind::Bounce));
        assert_eq!(v["kind"], "bounce");
        assert_eq!(v["edge"][1][2], 6.0);
        assert_eq!(v["drift"][1], 1.0);
        assert_eq!(v["status"], "likely");
        assert!(v["lip"].as_array().is_some_and(|l| l.is_empty()));
        assert!(v["need"].is_null() && v["fall"] == 0.5 && v.get("width").is_none());
        assert_eq!(v["candidate"], false);
    }

    #[test]
    fn explain_names_each_filter_finding() {
        let kept = superbounce::CrouchRegion {
            samples: 3,
            min: [0.0; 3],
            max: [0.1, 0.1, 0.0],
            widths: vec![([0.0, 0.0, 0.01], [0, 1], 0.05)],
            length: 0.08,
            reachable: true,
            reach: "reaches open floor at (0.00, 0.24) after 3 clear samples".into(),
            rejected: None,
            spot: Some(spot(Kind::Crouch)),
            suppressed_by: None,
            kept: true,
            rules: vec![
                superbounce::Verdict {
                    rule: "in play",
                    pass: true,
                    note: "stand z 0.01, lowest starting location (0.00, 0.00, 0.00)".into(),
                },
                superbounce::Verdict {
                    rule: "by a strip",
                    pass: false,
                    note: "nearest strip 9.00 away".into(),
                },
            ],
            status: superbounce::Status::Proven,
        };
        let t = explain_text(0, &kept);
        assert!(t.starts_with("region 0: 3 samples"), "{t}");
        assert!(
            t.contains("width 0.050 at (0.00, 0.00, 0.01) out (0, 1)"),
            "{t}"
        );
        assert!(t.contains("reachable: reaches open floor"), "{t}");
        assert!(
            t.contains("spot: crouch") && t.trim_end().ends_with("kept, proven"),
            "{t}"
        );
        assert!(t.contains("  in play: yes, stand z 0.01"), "{t}");
        assert!(
            t.contains("  by a strip: no, nearest strip 9.00 away"),
            "{t}"
        );
        let dropped = superbounce::CrouchRegion {
            widths: Vec::new(),
            reachable: false,
            reach: String::new(),
            rejected: Some("no exits".into()),
            spot: None,
            kept: false,
            rules: Vec::new(),
            ..kept
        };
        let t = explain_text(1, &dropped);
        assert!(
            t.contains("widths: not probed") && t.contains("not reachable: not walked"),
            "{t}"
        );
        assert!(t.trim_end().ends_with("dropped: no exits"), "{t}");
    }

    #[test]
    fn explain_judges_each_crease_and_names_the_shape() {
        let crease = Spot {
            shape: superbounce::Shape::Crease,
            launch: 5.2,
            ..spot(Kind::Bounce)
        };
        let b = superbounce::BounceExplain {
            creases: vec![
                superbounce::CreaseNote {
                    edge: [[1.8, -26.7, 2.1], [6.0, -26.7, 2.1]],
                    dihedral: 17.6,
                    spot: Some(crease),
                    rejected: None,
                },
                superbounce::CreaseNote {
                    edge: [[0.0; 3], [1.0, 0.0, 0.0]],
                    dihedral: 5.0,
                    spot: None,
                    rejected: Some("launch 0.4 units/s, under 3".into()),
                },
            ],
            spots: vec![crease],
        };
        let t = bounce_text(&b, 1.0);
        assert!(t.starts_with("2 concave creases within 1"), "{t}");
        assert!(
            t.contains("(6.00, -26.70, 2.10), 17.6 degrees: a candidate, launch 5.2"),
            "{t}"
        );
        assert!(t.contains("5.0 degrees: none: launch 0.4"), "{t}");
        assert!(t.contains("1 bounce spots within 1\n  bounce"), "{t}");
        assert!(
            line(&crease).contains("crease (candidate)  likely"),
            "{}",
            line(&crease)
        );
        assert_eq!(to_json(&crease)["shape"], "crease");
        assert_eq!(to_json(&crease)["candidate"], true);
        assert_eq!(to_json(&spot(Kind::Bounce))["shape"], "slot");
    }
}
