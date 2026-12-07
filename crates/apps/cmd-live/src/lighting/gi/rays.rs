//! `h2 lighting rays`: the GPU tracer's rate (gpu-lightmaps.md, slice 1),
//! written as a dated entry of `docs/engine/native-render/notes/gpu-ray-rate.md`.
use anyhow::{Context, Result, ensure};
use cli_help::Help;
use light_bake::bvh::{Bvh, Hit};
use light_bake::flat::{Ray, Scene};
use light_bake::gpu::Tracer;
use light_bake::mask::{Coverage, Masks};
use light_bake::transport::par_map;
use light_bake::{Tri, rays, rooms};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

static HELP: Help = Help {
    name: "h2 lighting rays",
    usage: &[
        "h2 lighting rays [--rays N] [--repeats N] [--rooms N] [--tiles N] [--no-note]",
        "h2 lighting rays --map NAME [--bsp N] [--disc ISO] [--rays N] [--repeats N] [--no-note]",
    ],
    summary: "Time the light bake's GPU ray tracer, on invented rooms or on a BSP's triangles.",
    commands: &[],
    options: &[
        ("--rays <N>", "rays to trace (default 4194304)"),
        ("--repeats <N>", "timed runs after a warm-up (default 8)"),
        ("--rooms <N>", "invented rooms, N by N (default 20)"),
        ("--tiles <N>", "cuts each invented wall into N tiles (default 8)"),
        ("--map <NAME>", "trace a disc map's BSP instead of invented rooms"),
        ("--bsp <N>", "scenario BSP of --map (default 0)"),
        ("--disc <ISO>", "the disc to read (default: the repo disc)"),
        ("--no-note", "print only; skip the dated entry in notes/gpu-ray-rate.md"),
    ],
    sections: &[],
    examples: &["h2 lighting rays", "h2 lighting rays --map lockout --bsp 1 --no-note"],
    see: &["docs/engine/native-render/lighting/gpu-lightmaps.md"],
};

/// gpu-lightmaps.md, "Slices", 1: go at this rate or more.
const GO: f64 = 50e6;
const NOTE: &str = "docs/engine/native-render/notes/gpu-ray-rate.md";
const CHECKED: usize = 100_000;

pub(in crate::lighting) fn run(mut args: impl Iterator<Item = String>) -> Result<()> {
    let (mut map, mut disc, mut bsp) = (None, None, None);
    let (mut count, mut repeats, mut rooms_n, mut tiles) = (1usize << 22, 8u32, 20u32, 8u32);
    let mut note = true;
    let mut line = vec!["h2 lighting rays".to_string()];
    while let Some(arg) = args.next() {
        let mut value = |name: &str| -> Result<String> {
            let v = args
                .next()
                .ok_or_else(|| HELP.error(format!("{name} needs a value")))?;
            line.push(format!("{name} {v}"));
            Ok(v)
        };
        match arg.as_str() {
            "--help" | "-h" => {
                HELP.exit();
            }
            "--rays" => count = value("--rays")?.parse()?,
            "--repeats" => repeats = value("--repeats")?.parse()?,
            "--rooms" => rooms_n = value("--rooms")?.parse()?,
            "--tiles" => tiles = value("--tiles")?.parse()?,
            "--map" if map.is_none() => map = Some(value("--map")?),
            "--bsp" if bsp.is_none() => bsp = Some(value("--bsp")?.parse::<usize>()?),
            "--disc" if disc.is_none() => disc = Some(PathBuf::from(value("--disc")?)),
            "--no-note" => note = false,
            _ => return Err(HELP.unknown(&arg)),
        }
    }
    ensure!(
        count > 0 && repeats > 0,
        "--rays and --repeats need at least 1"
    );

    let started = Instant::now();
    let (scene_name, tris, coverage) = match &map {
        Some(name) => {
            let (tris, coverage) = disc_level(name, disc, bsp.unwrap_or(0))?;
            (format!("{name} BSP {}", bsp.unwrap_or(0)), tris, coverage)
        }
        None => {
            let level = rooms::level([rooms_n; 2], tiles, 1);
            (
                format!("invented rooms, {rooms_n} by {rooms_n}, tiles {tiles}"),
                level.tris,
                level.coverage,
            )
        }
    };
    ensure!(!tris.is_empty(), "{scene_name} has no triangles");
    let loaded = started.elapsed();
    let masked = coverage
        .iter()
        .filter(|c| matches!(c, Coverage::Mask { .. }))
        .count();
    let masks = Masks::new(&coverage);
    let started = Instant::now();
    let bvh = Bvh::new(&tris);
    let scene = Scene::new(&tris, &bvh, &masks);
    let built = started.elapsed();
    let rays = rays::surface(&tris, count, 1);
    ensure!(
        rays.len() == count,
        "{scene_name} has no area to start rays on"
    );

    let ctx = gfx::GfxContext::headless().context("no GPU device for the tracer")?;
    let info = ctx.adapter.get_info();
    let device = format!("{} ({:?})", info.name, info.backend);
    let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
    let gpu_time = tracer.time(&rays, repeats);
    let traced = count as f64 * f64::from(repeats);
    let gpu_rate = traced / gpu_time.as_secs_f64();

    // The same rays on the CPU: the check, and the CPU's rate.
    let sample = &rays[..count.min(CHECKED)];
    let gpu_hits = tracer.trace(sample);
    let started = Instant::now();
    let cpu_hits = par_map(sample.len(), |i| closest(&bvh, &tris, &masks, &sample[i]));
    let cpu_time = started.elapsed();
    let cpu_rate = sample.len() as f64 / cpu_time.as_secs_f64();
    let same = cpu_hits
        .iter()
        .zip(&gpu_hits)
        .filter(|(c, g)| match (c, g.hit()) {
            (None, None) => true,
            (Some(c), Some(g)) => (c.t - g.t).abs() <= 1e-4 * c.t.max(1.0),
            _ => false,
        })
        .count();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());

    let go = gpu_rate >= GO;
    let rows = [
        (
            "scene".to_string(),
            format!(
                "{scene_name}: {} triangles, {} materials ({masked} masked), read in {:.2} s",
                grouped(tris.len()),
                coverage.len(),
                loaded.as_secs_f64()
            ),
        ),
        (
            "BVH".to_string(),
            format!(
                "{} wide nodes, {:.1} MB of buffers, built and flattened in {:.2} s",
                grouped(scene.wide.len()),
                scene.bytes() as f64 / 1e6,
                built.as_secs_f64()
            ),
        ),
        (
            "rays".to_string(),
            format!(
                "{} surface rays, {repeats} rounds after a warm-up",
                grouped(count)
            ),
        ),
        (
            "GPU".to_string(),
            format!(
                "{:.3} s: **{:.1} M rays a second**",
                gpu_time.as_secs_f64(),
                gpu_rate / 1e6
            ),
        ),
        (
            format!("CPU (`Bvh::closest`, {threads} threads)"),
            format!(
                "{} rays in {:.3} s: {:.1} M rays a second",
                grouped(sample.len()),
                cpu_time.as_secs_f64(),
                cpu_rate / 1e6
            ),
        ),
        (
            "agreement".to_string(),
            format!(
                "{} of {} rays hit at the CPU's distance",
                grouped(same),
                grouped(sample.len())
            ),
        ),
        (
            "bar".to_string(),
            format!(
                "{} (50 M rays a second, gpu-lightmaps.md slice 1)",
                if go { "go" } else { "no go" }
            ),
        ),
    ];
    let mut table = String::from("| | |\n|---|---|\n");
    for (k, v) in &rows {
        writeln!(table, "| {k} | {v} |")?;
    }
    println!("{device}\n{table}");
    if !note {
        return Ok(());
    }
    let root = git(&["rev-parse", "--show-toplevel"])
        .context("the note goes in a checkout: run in one, or pass --no-note")?;
    let commit = git(&["rev-parse", "--short", "HEAD"])?;
    let dirty = !git(&["status", "--porcelain", "--untracked-files=no"])?.is_empty();
    let mut entry = String::new();
    writeln!(entry, "## {}: {device}, {scene_name}\n", today())?;
    writeln!(
        entry,
        "Commit `{commit}`{}, `{}`.\n",
        if dirty { " with local changes" } else { "" },
        line.join(" ")
    )?;
    entry.push_str(&table);
    let path = Path::new(&root).join(NOTE);
    insert_entry(&path, &entry)?;
    println!("added to {}", path.display());
    Ok(())
}

fn closest(bvh: &Bvh, tris: &[Tri], masks: &Masks, r: &Ray) -> Option<Hit> {
    bvh.closest(tris, masks, r.origin, r.dir, r.limit)
}

/// A BSP's render triangles and each material's coverage sampled on its
/// cutout's grid over one UV unit (`GiGeometry::sampled`: the disc's
/// cutouts run a pixel shader the GPU tracer does not).
fn disc_level(
    name: &str,
    disc: Option<PathBuf>,
    bsp_index: usize,
) -> Result<(Vec<Tri>, Vec<Coverage>)> {
    use tags::{lighting::bsp_lightmaps, structure::StructureRender};
    let (mut map, mut files) = crate::bitmap::open(name, disc.clone())?;
    let palette = crate::lighting::scene_palette(disc);
    let pairs = bsp_lightmaps(&mut map)?;
    let &(bsp_tag, _) = pairs
        .get(bsp_index)
        .with_context(|| format!("BSP {bsp_index} outside {} scenario BSPs", pairs.len()))?;
    let bsp = StructureRender::read(&mut map, bsp_tag)?;
    let geometry = crate::lighting::solver::gi_geometry(&mut map, &mut files, &bsp, palette.as_ref())?;
    let tris = geometry
        .tris
        .iter()
        .map(|t| Tri {
            p: t.positions,
            uv: t.uv,
            material: t.material as u32,
            cluster: 0,
        })
        .collect();
    let coverage = (0..geometry.shaders.len()).map(|m| geometry.sampled(m)).collect();
    Ok((tris, coverage))
}

fn git(args: &[&str]) -> Result<String> {
    let out = Command::new("git").args(args).output().context("run git")?;
    ensure!(out.status.success(), "git {} failed", args.join(" "));
    Ok(String::from_utf8(out.stdout)?.trim().to_string())
}

/// Puts `entry` above the note's first entry (newest first), making the
/// note with its header when it is missing.
fn insert_entry(path: &Path, entry: &str) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => HEADER.to_string(),
        Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
    };
    let at = text.find("\n## ").map_or(text.len(), |i| i + 1);
    let (head, rest) = text.split_at(at);
    let mut out = head.trim_end().to_string();
    out.push_str("\n\n");
    out.push_str(entry.trim_end());
    out.push('\n');
    if !rest.is_empty() {
        out.push('\n');
        out.push_str(rest);
    }
    std::fs::write(path, out).with_context(|| format!("write {}", path.display()))
}

const HEADER: &str = "# GPU ray rate: the light bake's tracer

Evidence for [gpu-lightmaps.md](../lighting/gpu-lightmaps.md) (slice 1 and
\"Tiers and times\"). Entries are dated, newest first; `h2 lighting rays`
adds one. Nothing here states what the code does today; the design page
does.
";

/// 1234567 as `1,234,567`.
fn grouped(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Today's date in UTC, `YYYY-MM-DD`.
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let [y, m, d] = civil(secs / 86_400);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 as `[year, month, day]` (Hinnant's algorithm).
fn civil(days: u64) -> [u64; 3] {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    [yoe + era * 400 + u64::from(m <= 2), m, d]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_documents_every_flag() {
        // git's own flags, run as a subprocess.
        cli_help::assert_help_documented!(super::HELP, &["--short", "--show-toplevel", "--porcelain"]);
    }

    #[test]
    fn dates_numbers_and_entries_read_as_the_note_wants() {
        assert_eq!(civil(0), [1970, 1, 1]);
        assert_eq!(civil(20_791), [2026, 12, 4]);
        assert_eq!(civil(11_016), [2000, 2, 29]);
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(123_456), "123,456");
        let dir = std::env::temp_dir().join(format!("h2-ray-note-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("note.md");
        insert_entry(&path, "## 2026-12-01: a\n\nfirst\n").unwrap();
        insert_entry(&path, "## 2026-12-04: b\n\nsecond\n").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(text.starts_with("# GPU ray rate"));
        let (b, a) = (
            text.find("## 2026-12-04").unwrap(),
            text.find("## 2026-12-01").unwrap(),
        );
        assert!(b < a, "newest first:\n{text}");
        assert!(
            text.contains("does.\n\n## 2026-12-04: b\n\nsecond\n\n## 2026-12-01: a\n\nfirst\n"),
            "{text}"
        );
    }
}
