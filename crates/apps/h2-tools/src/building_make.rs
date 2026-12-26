//! `h2 building make PLAN --out DIR`: a `building.yaml` filled with the
//! disc's own modules (docs/apps/studio/building-tool.md, "Filling"). It
//! writes the plan with its pieces, a list of what is open and why, and a
//! picture, which is the game's own geometry: the folder must be outside
//! the Git checkout.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use building_kit::geom::{Vec3, add};
use building_kit::{
    Building, Finding, Library, Limits, Placed, Plan, Role, Trouble, check, generate, vary,
};

use super::building_cmd::{self, HELP};
use super::building_sheet::{Paint, Pane, Rgb, Sheet, View};

/// One picture's side, and the lines of text over it.
const PANE: usize = 720;
const HEADER: usize = 48;
const PAPER: Rgb = [30, 32, 36];
const INK: Rgb = [236, 236, 232];
const WALL: Rgb = [206, 202, 192];
const DOORWAY: Rgb = [242, 150, 40];
const STAIRS: Rgb = [120, 170, 230];
const FLOOR: Rgb = [150, 168, 124];
const PIER: Rgb = [190, 150, 210];
const GAP: Rgb = [255, 70, 60];
const SEAM: Rgb = [250, 232, 80];
const LEGEND: [(Rgb, &str); 7] = [
    (WALL, "wall"),
    (DOORWAY, "doorway"),
    (STAIRS, "stairs"),
    (FLOOR, "floor, ceiling"),
    (PIER, "pier"),
    (GAP, "gap"),
    (SEAM, "edges that do not meet"),
];

#[derive(Debug)]
struct Opts {
    plan: PathBuf,
    out: PathBuf,
    disc: Option<PathBuf>,
    vary: usize,
    pictures: bool,
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let (mut plan, mut out, mut disc) = (None, None, None);
    let (mut vary, mut pictures) = (0, true);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs DIR")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            "--vary" => {
                vary = args
                    .next()
                    .context("--vary needs N")?
                    .parse()
                    .context("--vary needs a whole number")?
            }
            "--no-pictures" => pictures = false,
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ if plan.is_some() => return Err(HELP.error("make takes one PLAN")),
            _ => plan = Some(PathBuf::from(a)),
        }
    }
    Ok(Opts {
        plan: plan.ok_or_else(|| HELP.error("make needs a PLAN"))?,
        out: out.ok_or_else(|| HELP.error("make needs --out DIR"))?,
        disc,
        vary,
        pictures,
    })
}

/// What a plan's files are called: its own name without the seed a building
/// made from it before was given.
fn stem(plan: &Path, seed: u64) -> String {
    let name = plan.file_stem().unwrap_or_default().to_string_lossy();
    let own = name.strip_suffix(&format!("-{seed}"));
    own.unwrap_or(&name).to_string()
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let o = parse(args)?;
    hud_kit::preview::guard(&o.out)?;
    let text =
        std::fs::read_to_string(&o.plan).with_context(|| format!("read {}", o.plan.display()))?;
    let plan = Plan::parse(&text).with_context(|| o.plan.display().to_string())?;
    let name = stem(&o.plan, plan.seed);

    let start = Instant::now();
    let (source, on_disc) = building_cmd::open(o.disc)?;
    let styles = building_cmd::styles(&on_disc, &[], Some(&plan.style))?;
    let style = styles.first().context("the plan names no style")?;
    let library = building_cmd::library(&source, style)?;
    let cut = start.elapsed();
    let mut made = vec![(plan.seed, generate(&plan, &library)?)];
    if o.vary > 0 {
        made.extend(vary(&plan, &library, o.vary)?);
    }
    let filled = start.elapsed();

    std::fs::create_dir_all(&o.out).with_context(|| format!("create {}", o.out.display()))?;
    let own = o.plan.canonicalize()?;
    for (seed, building) in &made {
        let file = |kind: &str| o.out.join(format!("{name}-{seed}.{kind}"));
        let yaml = file("yaml");
        if yaml.canonicalize().is_ok_and(|p| p == own) {
            bail!("{} is the plan itself; give another --out", yaml.display());
        }
        let whole = Plan {
            seed: *seed,
            pieces: building.placed.clone(),
            ..plan.clone()
        };
        let wrong = check(&whole, &library, &Limits::default())?;
        let list = list(&whole, &library, building, &wrong);
        std::fs::write(&yaml, whole.to_yaml()?)?;
        std::fs::write(file("txt"), &list)?;
        if o.pictures {
            draw(&whole, &library, building).write(&file("png"))?;
        }
        println!("{}", list.lines().next().unwrap_or_default());
    }
    println!("\nWritten to {}", o.out.display());
    eprintln!(
        "read and cut {:.1} s, filled {:.1} s",
        cut.as_secs_f32(),
        (filled - cut).as_secs_f32()
    );
    Ok(())
}

/// What stands, what is open and why, what else is wrong, and where edges do
/// not meet.
fn list(plan: &Plan, library: &Library, building: &Building, wrong: &[Finding]) -> String {
    let mut times: BTreeMap<(Role, &str), usize> = BTreeMap::new();
    for p in &building.placed {
        if let Some(m) = library.module(&p.module) {
            *times.entry((m.role, m.id.0.as_str())).or_insert(0) += 1;
        }
    }
    let trim = building.seams.iter().filter(|s| s.trim).count();
    let open: f32 = building.gaps.iter().map(|g| g.area).sum();
    let mut out = format!(
        "seed {}: {} pieces of {} modules, {} gaps ({open:.1} square units), {} joints need trim, {} do not meet\n",
        plan.seed,
        building.placed.len(),
        times.len(),
        building.gaps.len(),
        trim,
        building.seams.len() - trim,
    );
    // Writing to a string does not fail.
    let _ = writeln!(out, "style {}\n\nPieces", library.style.name);
    let mut rows: Vec<_> = times.into_iter().collect();
    rows.sort_by_key(|&((role, _), n)| (role, std::cmp::Reverse(n)));
    for ((role, id), n) in rows {
        let size = library.modules.iter().find(|m| m.id.0 == id);
        let [w, d, h] = size.map_or([0.0; 3], |m| m.size());
        let size = format!("{w:.1} x {d:.1} x {h:.1}");
        let _ = writeln!(out, "{n:>5}  {:<10}{size:<20}{id}", role.name());
    }
    let place = |[x, y, z]: Vec3| format!("{x:.2}, {y:.2}, {z:.2}");
    if !building.gaps.is_empty() {
        out += "\nGaps, the largest first\n";
    }
    let mut gaps: Vec<_> = building.gaps.iter().collect();
    gaps.sort_by(|a, b| b.area.total_cmp(&a.area));
    for g in gaps {
        let _ = writeln!(
            out,
            "{:>7.2}  {} at {}. {}",
            g.area,
            g.closes,
            place(g.at),
            g.why
        );
    }
    let wrong: Vec<&Finding> = wrong.iter().filter(|f| f.trouble != Trouble::Gap).collect();
    if !wrong.is_empty() {
        out += "\nWhat else is wrong\n";
    }
    for f in wrong {
        let _ = writeln!(out, "  at {}. {}", place(f.at), f.says);
    }
    if !building.seams.is_empty() {
        out += "\nJoints that show\n";
    }
    for s in &building.seams {
        let what = if s.trim {
            "needs trim"
        } else {
            "does not meet"
        };
        let _ = writeln!(
            out,
            "  {} at {}, {:.1} high: {what}",
            s.closes,
            place(s.at),
            s.height
        );
    }
    out
}

fn colour(role: Role) -> Rgb {
    match role {
        Role::Doorway => DOORWAY,
        Role::Stairs => STAIRS,
        Role::Floor | Role::Roof | Role::Bridge => FLOOR,
        Role::Buttress => PIER,
        _ => WALL,
    }
}

/// A placed piece's triangles, counter-clockwise from the side each shows.
fn faces<'a>(library: &'a Library, p: &'a Placed) -> impl Iterator<Item = [Vec3; 3]> + 'a {
    let module = library.module(&p.module);
    module.into_iter().flat_map(|m| &m.faces).map(move |f| {
        let [a, b, c] = f.corners.map(|c| p.at.point(c.position));
        if p.at.mirror { [a, c, b] } else { [a, b, c] }
    })
}

/// The building from outside, then each storey from above with what is over
/// its rooms left out.
fn draw(plan: &Plan, library: &Library, building: &Building) -> Sheet {
    let corners = || {
        let rooms = plan.floors.iter().flat_map(|f| &f.rooms);
        rooms.flat_map(|r| &r.outline)
    };
    let edge =
        |k: usize, start: f32, pick: fn(f32, f32) -> f32| corners().map(|p| p[k]).fold(start, pick);
    let low = [0, 1].map(|k| edge(k, f32::INFINITY, f32::min) - 2.0);
    let high = [0, 1].map(|k| edge(k, f32::NEG_INFINITY, f32::max) + 2.0);
    let round = |from: f32, to: f32| [[low[0], low[1], from], [high[0], high[1], to]];

    let mut panes = vec![(
        "From outside".to_string(),
        [-0.6, -0.8, 0.6],
        round(-1.0, plan.level(plan.floors.len()) + 2.0),
    )];
    for (i, f) in plan.floors.iter().enumerate() {
        let level = plan.level(i);
        let to = level + f.height - plan.slab - 0.1;
        panes.push((f.name.clone(), [-0.3, -0.4, 1.0], round(level - 0.1, to)));
    }

    let mut sheet = Sheet::new(panes.len() * PANE, HEADER + PANE);
    let mut x = 8;
    for (colour, what) in LEGEND {
        sheet.fill([x, 6], [14, 14], colour);
        sheet.text([x + 20, 9], 400, 1, INK, what);
        x += 20 + 8 * what.len() + 20;
    }
    for (i, (title, eye, within)) in panes.into_iter().enumerate() {
        let view = View::new(eye, within, [PANE; 2]);
        let mut pane = Pane::new([PANE; 2], PAPER);
        for (n, p) in building.placed.iter().enumerate() {
            let role = library.module(&p.module).map_or(Role::Wall, |m| m.role);
            // Neighbours in the list differ.
            let tone = 0.76 + 0.08 * (n % 4) as f32;
            let paint = Paint {
                colour: colour(role).map(|c| (f32::from(c) * tone) as u8),
                back: None,
                lines: false,
                within,
            };
            for face in faces(library, p) {
                pane.face(&view, face, &paint);
            }
        }
        let is_in = |p: Vec3| p[2] >= within[0][2] && p[2] <= within[1][2];
        for g in building.gaps.iter().filter(|g| is_in(g.at)) {
            for k in 0..4 {
                pane.line(&view, g.outline[k], g.outline[(k + 1) % 4], GAP);
            }
        }
        for s in building.seams.iter().filter(|s| !s.trim && is_in(s.at)) {
            let up = [0.0, 0.0, 0.5 * s.height];
            pane.line(&view, add(s.at, up.map(|x| -x)), add(s.at, up), SEAM);
        }
        sheet.paste([i * PANE, HEADER], &pane);
        sheet.text([i * PANE + 8, 28], PANE - 16, 2, INK, &title);
    }
    sheet
}

#[cfg(test)]
mod tests {
    use building_kit::{Corner, Face, Material, Part, Settings, Structure, Style};

    use super::*;

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn make_needs_one_plan_and_somewhere_to_write() {
        assert!(parse(words(&["a.yaml"])).is_err());
        assert!(parse(words(&["--out", "x"])).is_err());
        assert!(parse(words(&["a.yaml", "b.yaml", "--out", "x"])).is_err());
        assert!(parse(words(&["a.yaml", "--out", "x", "--vary", "few"])).is_err());
        let o = parse(words(&["a.yaml", "--out", "x", "--vary", "3"])).unwrap();
        assert_eq!((o.plan, o.vary, o.pictures), ("a.yaml".into(), 3, true));
    }

    #[test]
    fn a_building_made_again_keeps_its_name() {
        assert_eq!(stem(Path::new("a/temple.yaml"), 7), "temple");
        assert_eq!(stem(Path::new("a/temple-7.yaml"), 7), "temple");
        assert_eq!(stem(Path::new("a/temple-17.yaml"), 7), "temple-17");
    }

    /// A floor 4 by 4 and nothing else.
    fn floor() -> Library {
        let [a, b, c, d] = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        let faces = [[a, b, c], [a, c, d]].map(|t: [[f32; 2]; 3]| Face {
            corners: t.map(|p| Corner {
                position: [p[0], p[1], 0.0],
                normal: [0.0, 0.0, 1.0],
                uv: [0.0; 2],
            }),
            material: 0,
            part: Part::Room(0),
        });
        let structure = Structure {
            level: "invented".into(),
            materials: vec![Material::new("stone_floor", false)],
            faces: faces.to_vec(),
            ..Structure::default()
        };
        let style = Style::of_level("invented");
        Library::read(&style, &[structure], &Settings::default()).unwrap()
    }

    #[test]
    fn what_stands_and_what_does_not_are_listed_and_drawn() {
        let library = floor();
        let plan = Plan::parse(
            "
version: 1
style: invented
seed: 7
outside: false
floors:
  - name: Ground floor
    height: 3.5
    rooms:
      - name: Hall
        outline: [[0, 0], [4, 0], [4, 4], [0, 4]]
        roof: open
",
        )
        .unwrap();
        let building = generate(&plan, &library).unwrap();
        assert_eq!((building.placed.len(), building.gaps.len()), (1, 4));
        let wrong = [Finding {
            trouble: Trouble::Unreachable,
            at: [2.0, 2.0, 0.0],
            says: "Hall cannot be reached from outside.".into(),
        }];
        let text = list(&plan, &library, &building, &wrong);
        assert!(text.contains("  at 2.00, 2.00, 0.00. Hall cannot be reached from outside.\n"));
        let first = "seed 7: 1 pieces of 1 modules, 4 gaps (48.0 square units), 0 joints need trim, 0 do not meet";
        assert_eq!(text.lines().next(), Some(first));
        assert!(text.contains("4.0 x 4.0 x 0.0"), "{text}");
        assert!(text.contains(
            "  12.00  Ground floor, Hall, wall 1 at 2.00, 0.00, 1.50. invented has no wall."
        ));

        let all: Vec<Vec3> = faces(&library, &building.placed[0]).flatten().collect();
        assert!(all.iter().all(|p| p[0] >= -0.01 && p[0] <= 4.01));
        let sheet = draw(&plan, &library, &building);
        // From above, the floor's middle, and a gap's outline somewhere.
        let [r, g, b] = sheet.at(PANE + PANE / 2, HEADER + PANE / 2);
        assert!(g > r && g > b);
        let red = |x: usize, y: usize| sheet.at(x, y)[0] > 200 && sheet.at(x, y)[1] < 110;
        assert!((0..PANE).any(|x| (0..PANE).any(|y| red(PANE + x, HEADER + y))));
    }
}
