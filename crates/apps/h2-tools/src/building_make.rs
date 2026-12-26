//! `h2 building make --style KEY --out DIR`: new buildings from a style's own
//! whole structures (docs/apps/studio/building-tool.md, "Chunks"). It finds
//! and cuts the structures as `h2 structures` does, tries many buildings,
//! and writes the best, each with its picture and its file, and a report
//! that holds them against the game's. The pictures are the game's own
//! geometry: the folder must be outside the Git checkout.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use building_chunks::chunk::faces;
use building_chunks::grow::Miss;
use building_chunks::step::unmet;
use building_chunks::stock::CUTTER;
use building_chunks::{
    Axis, Chunk, Judged, Made, Mass, Palette, Source, Stock, Study, Styled, Wish,
};
use building_kit::geom::Vec3;
use building_kit::{Library, Plan, Style};
use content_hash::Sha256;
use editor_core::MapSource;
use level_read::{side_by_side, structures};
use structure_pack::{Kind, Proposal, Recipes, Settings, choose, find, number};

use super::building_cmd::{self, HELP};
use super::building_sheet::{Paint, Pane, Rgb, Sheet, View};
use super::structures_look::Looks;

/// Buildings kept, and tried, unless asked otherwise.
const COUNT: usize = 12;
const TRIES: usize = 1500;
/// The most structures of a level that are part of nothing, and as many
/// parts of each.
const MOST: usize = 12;
/// Anything smaller than this, in square units, is no building.
const SMALL: f32 = 40.0;
/// The header of a map.
const HEADER_BYTES: u64 = 2048;
/// Metres to a unit.
const METRES: f32 = 3.048;
/// How high the eyes of someone standing are.
const EYES: f32 = 0.62;
/// How far round a building its ground is drawn.
const ROUND: f32 = 60.0;

const SKY: Rgb = [112, 124, 138];
const EARTH: Rgb = [104, 98, 78];
const PAPER: Rgb = [30, 32, 36];
const INK: Rgb = [236, 236, 232];
const FAINT: Rgb = [160, 164, 170];
const PLAIN: Rgb = [176, 172, 164];
const OPEN: Rgb = [255, 70, 60];
const SEAM: Rgb = [250, 200, 70];

/// On a sheet: a building from the front, and from higher up beside it.
const FRONT: [usize; 2] = [640, 400];
const ABOVE: [usize; 2] = [520, 400];
const COLUMNS: usize = 2;
const LABEL: usize = 62;
const HEADER: usize = 40;
/// Alone, one under the other.
const LARGE: [[usize; 2]; 2] = [[1600, 900], [1600, 900]];

#[derive(Debug)]
struct Opts {
    style: String,
    out: PathBuf,
    disc: Option<PathBuf>,
    plan: Option<PathBuf>,
    count: usize,
    tries: usize,
    pictures: bool,
    /// Read off the disc whatever was kept.
    fresh: bool,
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let (mut style, mut out, mut disc, mut plan) = (None, None, None, None);
    let (mut count, mut tries, mut pictures) = (COUNT, TRIES, true);
    let mut fresh = false;
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        let mut next = |what: &str| args.next().with_context(|| format!("{a} needs {what}"));
        let whole = |text: String| {
            let number = text.parse::<usize>();
            number.with_context(|| format!("{text:?} is not a whole number"))
        };
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--style" => style = Some(next("KEY")?),
            "--out" => out = Some(PathBuf::from(next("DIR")?)),
            "--disc" => disc = Some(PathBuf::from(next("ISO")?)),
            "--plan" => plan = Some(PathBuf::from(next("FILE")?)),
            "--count" => count = whole(next("N")?)?,
            "--tries" => tries = whole(next("N")?)?,
            "--no-pictures" => pictures = false,
            "--fresh" => fresh = true,
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            s => return Err(HELP.error(format!("make takes no {s:?}; name a --style"))),
        }
    }
    Ok(Opts {
        style: style.ok_or_else(|| HELP.error("make needs --style KEY"))?,
        out: out.ok_or_else(|| HELP.error("make needs --out DIR"))?,
        disc,
        plan,
        count,
        tries,
        pictures,
        fresh,
    })
}

/// The structures of one level, cut out and closed.
fn level(source: &MapSource, name: &str, recipes: &Recipes) -> Result<Stock> {
    let row = recipes
        .level(name)
        .with_context(|| format!("the recipe file has no level {name}"))?;
    let words = row.words();
    let mut clock = Clock::new();
    let read = structures::level(source, name, false)?;
    clock.tick("read");
    let found = side_by_side(usize::MAX, read.levels.len(), |i| {
        find(&read.levels[i], row, &Settings::default()).proposals
    });
    let mut proposals: Vec<Proposal> = found.into_iter().flatten().collect();
    let left = choose(&mut proposals, MOST);
    number(&mut proposals, row);
    clock.tick("found");
    let all = proposals.len();
    // What nobody built, what only lies about and what is only seen from
    // afar is no building, and one of two that are alike is enough.
    let mut kept: Vec<&Proposal> = Vec::new();
    for p in &proposals {
        let is_building = p.taken.area >= SMALL
            && p.backdrop.is_none()
            && !matches!(p.recipe.kind, Kind::Rock | Kind::Props);
        if is_building && !kept.iter().any(|k| is_alike(k, p)) {
            kept.push(p);
        }
    }
    let mut looks = Looks::open(source, name)?;
    let mut palette = Palette::default();
    let mut out = Stock::default();
    for (level, shaders) in read.levels.iter().zip(&read.shaders) {
        let bsp = level.structure.bsp;
        let here: Vec<&Proposal> = kept
            .iter()
            .copied()
            .filter(|p| p.recipe.bsp == bsp)
            .collect();
        if here.is_empty() {
            continue;
        }
        let library = Library::read(
            &Style::of_level(name),
            std::slice::from_ref(&level.structure),
            &building_kit::Settings::default(),
        )?;
        clock.tick("cut into pieces");
        let settled = side_by_side(usize::MAX, here.len(), |i| {
            let mut p = here[i].clone();
            p.settle(level, &words, &library);
            p
        });
        for p in &settled {
            out.sources
                .extend(Source::new(level, p, &words, &mut palette));
        }
        clock.tick("closed");
        let own = looks.colours(shaders);
        for (material, colour) in level.structure.materials.iter().zip(own) {
            let id = usize::from(palette.id(material));
            if out.colours.len() <= id {
                out.colours.resize(id + 1, None);
            }
            out.colours[id] = out.colours[id].or(colour);
        }
        clock.tick("colours");
    }
    out.materials = palette.materials;
    out.colours.resize(out.materials.len(), None);
    out.notes.push(format!(
        "{} ({name}): {all} structures and parts, {} of them kept, {} left out, {} sections did not decode; {}",
        row.title,
        kept.len(),
        left.len(),
        read.failed,
        clock.says()
    ));
    Ok(out)
}

/// Whether two proposals are of the same geometry, placed twice or in two
/// structure BSPs.
fn is_alike(a: &Proposal, b: &Proposal) -> bool {
    let size = |p: &Proposal| {
        let [low, high] = p.taken.bounds;
        let (x, y) = (high[0] - low[0], high[1] - low[1]);
        [x.min(y), x.max(y), high[2] - low[2]]
    };
    let (own, theirs) = (size(a), size(b));
    a.taken.faces.len() == b.taken.faces.len()
        && (a.taken.area - b.taken.area).abs() <= 0.002 * a.taken.area
        && (0..3).all(|k| (own[k] - theirs[k]).abs() <= 0.05)
}

/// How long each part of a job took, together.
struct Clock {
    last: Instant,
    parts: Vec<(&'static str, f32)>,
}

impl Clock {
    fn new() -> Clock {
        Clock {
            last: Instant::now(),
            parts: Vec::new(),
        }
    }

    /// What was done since the last tick was `part`.
    fn tick(&mut self, part: &'static str) {
        let long = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        match self.parts.iter_mut().find(|p| p.0 == part) {
            Some((_, all)) => *all += long,
            None => self.parts.push((part, long)),
        }
    }

    fn says(&self) -> String {
        let parts = self
            .parts
            .iter()
            .map(|(part, s)| format!("{part} {s:.1} s"));
        parts.collect::<Vec<_>>().join(", ")
    }
}

/// Where a style's structures are kept once they are cut out: named by the
/// maps as the disc has them, the recipes and the cutter.
fn kept_at(dir: &Path, source: &MapSource, style: &Style, recipes: &Recipes) -> Result<PathBuf> {
    let mut says = format!("{CUTTER}\n{}\n{recipes:?}\n", style.key).into_bytes();
    for level in &style.levels {
        let (path, region) = source.location(level)?;
        let (from, long) = match region {
            Some(region) => region,
            None => (0, std::fs::metadata(&path)?.len()),
        };
        says.extend(level.as_bytes());
        says.extend(long.to_le_bytes());
        // A map's header has its build and a checksum of the rest.
        let mut file = std::fs::File::open(&path)?;
        file.seek(SeekFrom::Start(from))?;
        file.take(long.min(HEADER_BYTES)).read_to_end(&mut says)?;
    }
    let key = Sha256::of(&says).to_string();
    Ok(dir.join(format!("{}.{}.chunks", style.key, &key[..16])))
}

/// Keeps a style's structures, and lets go of what was kept for it before.
fn keep(file: &Path, style: &Style, stock: &Stock) -> Result<()> {
    let bytes = stock.to_bytes().context("the structures do not write")?;
    let dir = file.parent().context("no folder")?;
    std::fs::create_dir_all(dir)?;
    // Whole or not at all, whoever else is writing it.
    let part = file.with_extension(format!("part-{}", std::process::id()));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, file)?;
    let before = format!("{}.", style.key);
    for entry in std::fs::read_dir(dir)?.flatten() {
        let name = entry.file_name();
        let is_old = name
            .to_str()
            .is_some_and(|n| n.starts_with(&before) && n.ends_with(".chunks"));
        if is_old && entry.path() != file {
            // One another run has open goes the next time.
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// A style's structures: as they were kept, or off the disc.
fn stock(o: &Opts, source: &MapSource, style: &Style) -> Result<Stock> {
    let recipes = Recipes::built_in().map_err(|e| anyhow!("the committed recipes: {e}"))?;
    let file = kept_at(
        &agent_proto::cache_dir().join("buildings"),
        source,
        style,
        &recipes,
    )?;
    if !o.fresh
        && let Ok(bytes) = std::fs::read(&file)
        && let Some(mut stock) = Stock::from_bytes(&bytes)
    {
        stock.notes.push(format!("as kept in {}", file.display()));
        return Ok(stock);
    }
    let read = side_by_side(usize::MAX, style.levels.len(), |i| {
        let name = &style.levels[i];
        level(source, name, &recipes).with_context(|| format!("reading {name}"))
    });
    let mut out = Stock::default();
    for own in read {
        out.add(own?);
    }
    if let Err(e) = keep(&file, style, &out) {
        // The buildings are made all the same.
        out.notes.push(format!("not kept for the next time: {e:#}"));
    }
    Ok(out)
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let o = parse(args)?;
    hud_kit::preview::guard(&o.out)?;
    let wish = match &o.plan {
        Some(file) => {
            let text = std::fs::read_to_string(file)
                .with_context(|| format!("read {}", file.display()))?;
            Wish::of(&Plan::parse(&text).with_context(|| file.display().to_string())?)
        }
        None => Wish::default(),
    };
    let (source, on_disc) = building_cmd::open(o.disc.clone())?;
    let styles = building_cmd::styles(&on_disc, &[], Some(&o.style))?;
    let style = styles.first().context("no such style")?;
    std::fs::create_dir_all(o.out.join("each"))
        .with_context(|| format!("create {}", o.out.display()))?;

    let start = Instant::now();
    let read = stock(&o, &source, style)?;
    if read.sources.is_empty() {
        bail!("{} has no whole structures to build from", style.name);
    }
    let found = start.elapsed().as_secs_f32();
    let materials = read.materials;
    let studies = side_by_side(usize::MAX, read.sources.len(), |i| {
        Study::new(&read.sources[i], &materials)
    });
    let styled = Styled::studied(read.sources, materials, studies);
    let measured = start.elapsed().as_secs_f32();

    let tried = side_by_side(usize::MAX, o.tries, |i| styled.attempt(i as u64 + 1, &wish));
    let mut misses: BTreeMap<Miss, usize> = BTreeMap::new();
    let mut good = Vec::new();
    for t in tried {
        match t {
            Ok(made) => good.push(made),
            Err(miss) => *misses.entry(miss).or_default() += 1,
        }
    }
    let kept = good.len();
    let best = styled.best(good, o.count);
    let built = start.elapsed().as_secs_f32();

    let mut report = format!("{}\n", style.name);
    for note in &read.notes {
        let _ = writeln!(report, "  {note}");
    }
    let _ = writeln!(
        report,
        "structures ready in {found:.1} s, measured in {:.1} s, {} tried in {:.1} s\n",
        measured - found,
        o.tries,
        built - measured
    );
    report += &of_the_game(&styled);
    let _ = writeln!(report, "\n{} tried, {kept} closed and new", o.tries);
    for (miss, n) in &misses {
        let _ = writeln!(report, "  {n:>5}  {}", miss.says());
    }
    report += &made_here(&styled, &best);
    std::fs::write(o.out.join(format!("{}-made.txt", style.key)), &report)?;
    print!("{report}");

    for m in &best {
        let form = styled.form(m, &style.key).to_yaml()?;
        let file = o
            .out
            .join("each")
            .join(format!("{}-{}.yaml", style.key, m.seed));
        std::fs::write(file, form)?;
    }
    if o.pictures {
        let start = Instant::now();
        draw(&o.out, style, &styled, &best, &read.colours)?;
        println!("Drawn in {:.1} s", start.elapsed().as_secs_f32());
    }
    println!("Written to {}", o.out.display());
    Ok(())
}

fn metres([x, y, z]: Vec3) -> String {
    let [x, y, z] = [x.max(y), x.min(y), z].map(|s| s * METRES);
    format!("{x:.0} x {y:.0} x {z:.0} m")
}

fn numbers(j: &Judged) -> String {
    let rhythm = j
        .rhythm
        .map_or("-".into(), |r| format!("{:.0}%", 100.0 * r));
    let stairs = match j.stairs.flights {
        0 => "-".to_string(),
        n => format!("{n}, {:.1} m", j.stairs.rise * METRES),
    };
    format!(
        "{:>18}{:>7}{:>6.0}%{:>8.1}{:>5}{:>7.0}%{:>6}{:>8}{:>7}{:>11}{:>6}{:>6.0}%{:>6.1}{:>8.1}{:>6.0}%{:>6.0}%",
        metres(j.size),
        j.faces,
        100.0 * j.depth,
        j.breaks,
        j.ways,
        100.0 * j.leaning,
        j.doors,
        j.openings - j.doors,
        rhythm,
        stairs,
        j.stairs.ramps,
        100.0 * j.backs,
        j.holes,
        j.hanging,
        100.0 * j.under,
        100.0 * j.apart
    )
}

fn heads(what: &str) -> String {
    format!(
        "{what:<26}{:>18}{:>7}{:>7}{:>8}{:>5}{:>8}{:>6}{:>8}{:>7}{:>11}{:>6}{:>7}{:>6}{:>8}{:>7}{:>7}",
        "size",
        "faces",
        "depth",
        "corners",
        "ways",
        "leaning",
        "doors",
        "windows",
        "evenly",
        "stairs",
        "ramps",
        "backs",
        "open",
        "hanging",
        "sunk",
        "apart"
    )
}

/// The game's own structures and what each could be cut into.
fn of_the_game(styled: &Styled) -> String {
    let mut out = heads("The game's own") + "  bays storeys plain wings  built from\n";
    let mut largest: Vec<String> = Vec::new();
    for (i, s) in styled.sources.iter().enumerate() {
        let study = &styled.studies[i];
        let all = &study.chunks;
        let own = |c: &&Chunk| c.cut.wing.is_none();
        let count = |name: &str| all.iter().filter(own).filter(|c| c.name() == name).count();
        let mut why: Vec<String> = Vec::new();
        if s.hangs {
            why.push("met no ground".into());
        }
        if s.cliff {
            why.push("stands on a cliff".into());
        }
        if s.levels.len() > 1 {
            why.push(format!("in {} levels", s.levels.len()));
        }
        if s.unlit > 0 {
            why.push(format!("{} glowing strips unlit", s.unlit));
        }
        if s.buried > 0.5 {
            why.push(format!("foot runs {:.1} m down", s.buried * METRES));
        }
        if !s.joints.is_empty() {
            let names: Vec<&str> = s.joints.iter().map(|j| j.name.as_str()).collect();
            why.push(format!("open at {}", names.join(", ")));
        }
        let used = match styled.weight(i) {
            w if w >= 1.0 => "yes",
            w if w <= 0.0 => "no",
            _ => "seldom",
        };
        why.extend(study.judged.parted(styled.band.apart));
        let _ = writeln!(
            out,
            "{:<26}{}{:>6}{:>8}{:>6}{:>6}  {used}{}{}",
            s.key,
            numbers(&study.judged),
            count("bay"),
            count("storey"),
            count("plain stretch"),
            all.len() - all.iter().filter(own).count(),
            if why.is_empty() { "" } else { ": " },
            why.join(", ")
        );
        let changing = all.iter().filter(own).filter(|c| !c.plain);
        if let Some(c) = changing.max_by_key(|c| faces(&s.mass, c)) {
            largest.push(format!(
                "  {}: a {} of {:.1} m, {} triangles",
                s.key,
                c.name(),
                c.long() * METRES,
                faces(&s.mass, c)
            ));
        }
    }
    let band = &styled.band;
    let _ = writeln!(out, "\nThe style's range, over its whole structures");
    let names = Judged::default().measures().map(|m| m.0);
    for (k, name) in names.into_iter().enumerate() {
        let _ = writeln!(
            out,
            "  {name:<26}{:.2} to {:.2}, middle {:.2}",
            band.low[k], band.high[k], band.middle[k]
        );
    }
    if !largest.is_empty() {
        out += "\nThe chunk with the most in it, of each structure that has one\n";
        out += &(largest.join("\n") + "\n");
    }
    out
}

/// What was made, each under the structure it began as.
fn made_here(styled: &Styled, best: &[Made]) -> String {
    if best.is_empty() {
        return "\nNothing worth showing came of it\n".into();
    }
    let mut out = "\n".to_string() + &heads("Made") + "\n";
    for m in best {
        let base = &styled.sources[m.base];
        let _ = writeln!(out, "{:<26}{}", m.seed, numbers(&m.judged));
        let own = numbers(&styled.studies[m.base].judged);
        let _ = writeln!(out, "  {:<24}{own}", format!("from {}", base.key));
        for step in &m.steps {
            let _ = writeln!(out, "    {}", step.says());
        }
        let open: f32 = m.seams.iter().map(|s| s.open).sum();
        let _ = writeln!(
            out,
            "    {} seams, {open:.2} units of them open, texture jumps on {:.0}%; {:.2} from the game's nearest",
            m.seams.len(),
            100.0 * m.texture / m.steps.len().max(1) as f32,
            styled.band.off(&m.judged)
        );
    }
    out
}

/// A building and what to call it.
struct Shown<'a> {
    mass: &'a Mass,
    front: [f32; 2],
    seams: Vec<(Axis, f32)>,
    lines: [String; 4],
}

impl Shown<'_> {
    fn bounds(&self) -> [Vec3; 2] {
        // What is under the ground is not seen.
        let standing = self.mass.standing();
        standing.map_or_else(|| self.mass.bounds(), |(bounds, _)| bounds)
    }

    fn colour(&self, colours: &[Option<Rgb>], material: u16) -> Rgb {
        let own = colours.get(usize::from(material)).copied().flatten();
        own.unwrap_or(PLAIN)
    }

    fn faces(&self, pane: &mut Pane, view: &View, colours: &[Option<Rgb>], lines: bool) {
        for s in &self.mass.skins {
            let colour = self.colour(colours, s.material);
            let paint = Paint {
                colour,
                // The back of a face is the same thing in the dark.
                back: Some(colour.map(|c| (u16::from(c) * 2 / 5) as u8)),
                lines,
                within: ANYWHERE,
            };
            pane.face(view, s.points(), &paint);
        }
    }

    fn ground(&self, pane: &mut Pane, view: &View) {
        let [low, high] = self.bounds();
        let [x, y] = [low[0] - ROUND, low[1] - ROUND];
        let [u, v] = [high[0] + ROUND, high[1] + ROUND];
        let paint = Paint {
            colour: EARTH,
            back: None,
            lines: false,
            within: ANYWHERE,
        };
        pane.face(view, [[x, y, 0.0], [u, y, 0.0], [u, v, 0.0]], &paint);
        pane.face(view, [[x, y, 0.0], [u, v, 0.0], [x, v, 0.0]], &paint);
    }

    /// As someone who stands before it sees it.
    fn standing(&self, size: [usize; 2], colours: &[Option<Rgb>]) -> Pane {
        let mut pane = Pane::new(size, SKY);
        let [x, y] = self.front;
        let view = View::standing([x, y, 0.0], EYES, self.bounds(), size);
        self.ground(&mut pane, &view);
        self.faces(&mut pane, &view, colours, false);
        pane
    }

    /// From higher up, a third of the way round from its front, with lines a
    /// unit apart and what is open in red.
    fn above(&self, size: [usize; 2], colours: &[Option<Rgb>]) -> Pane {
        let mut pane = Pane::new(size, PAPER);
        let [x, y] = self.front;
        let (s, c) = 35f32.to_radians().sin_cos();
        let eye = [c * x - s * y, s * x + c * y, 0.5];
        let view = View::new(eye, self.bounds(), size);
        self.faces(&mut pane, &view, colours, true);
        // Nothing under the ground shows.
        for [a, b] in &self.mass.open {
            if a[2].max(b[2]) > 0.0 {
                pane.line(&view, *a, *b, OPEN);
            }
        }
        for (axis, at) in &self.seams {
            let sides = self.mass.at_cut(*axis, *at);
            for ([a, b], _) in &sides[0] {
                pane.line(&view, *a, *b, SEAM);
            }
        }
        pane
    }

    fn label(&self, sheet: &mut Sheet, at: [usize; 2], width: usize) {
        let [name, size, how, more] = &self.lines;
        sheet.text(at, width, 2, INK, name);
        for (i, line) in [size, how, more].into_iter().enumerate() {
            sheet.text([at[0], at[1] + 20 + 12 * i], width, 1, FAINT, line);
        }
    }
}

const ANYWHERE: [Vec3; 2] = [[f32::NEG_INFINITY; 3], [f32::INFINITY; 3]];

fn sheet(title: &str, shown: &[Shown], colours: &[Option<Rgb>]) -> Sheet {
    let cell = [FRONT[0] + ABOVE[0] + 12, FRONT[1] + LABEL];
    let rows = shown.len().div_ceil(COLUMNS);
    let wide = COLUMNS * cell[0];
    let mut out = Sheet::new(wide, HEADER + rows * cell[1]);
    out.text([8, 8], wide - 16, 2, INK, title);
    let panes = side_by_side(usize::MAX, shown.len(), |i| {
        let s = &shown[i];
        (s.standing(FRONT, colours), s.above(ABOVE, colours))
    });
    for (i, (s, (front, above))) in shown.iter().zip(&panes).enumerate() {
        let at = [i % COLUMNS * cell[0], HEADER + i / COLUMNS * cell[1]];
        out.paste(at, front);
        out.paste([at[0] + FRONT[0], at[1]], above);
        s.label(&mut out, [at[0] + 6, at[1] + FRONT[1] + 4], cell[0] - 12);
    }
    out
}

/// What a building measures, in two lines for under its picture.
fn told(j: &Judged) -> [String; 2] {
    [
        format!("{}, {} triangles", metres(j.size), j.faces),
        format!(
            "{:.0}% of its outside has depth, {:.1} skyline corners in 10 m, faces {} ways, {:.0}% leans, {} doors, {} windows, {:.1} units open",
            100.0 * j.depth,
            j.breaks,
            j.ways,
            100.0 * j.leaning,
            j.doors,
            j.openings - j.doors,
            j.holes + j.hanging
        ),
    ]
}

fn draw(
    out: &Path,
    style: &Style,
    styled: &Styled,
    best: &[Made],
    colours: &[Option<Rgb>],
) -> Result<()> {
    let mut own: Vec<usize> = (0..styled.sources.len()).collect();
    // What buildings are begun from first, then the largest.
    own.sort_by(|a, b| {
        let area = |i: usize| styled.sources[i].mass.area();
        let good = |i: usize| styled.weight(i) >= 1.0;
        good(*b)
            .cmp(&good(*a))
            .then_with(|| area(*b).total_cmp(&area(*a)))
    });
    let of_game: Vec<Shown> = own
        .iter()
        .take(COUNT.max(best.len()))
        .map(|&i| {
            let s = &styled.sources[i];
            let [size, more] = told(&styled.studies[i].judged);
            Shown {
                mass: &s.mass,
                front: s.front,
                seams: Vec::new(),
                lines: [
                    format!("{}, the game's own", s.key),
                    size,
                    more,
                    s.recipe.note.clone(),
                ],
            }
        })
        .collect();
    let title = format!("{}: the game's own structures on level ground", style.name);
    sheet(&title, &of_game, colours).write(&out.join(format!("{}-game.png", style.key)))?;
    if best.is_empty() {
        return Ok(());
    }

    let made: Vec<Shown> = best
        .iter()
        .map(|m| {
            let base = &styled.sources[m.base];
            let [size, more] = told(&m.judged);
            let how: Vec<String> = m.steps.iter().map(|s| s.says()).collect();
            // Seams later steps moved are no longer where they were made.
            let seams = m.seams.iter().map(|s| (s.axis, s.at));
            let still = seams.filter(|(axis, at)| unmet(&m.mass, *axis, *at) <= 0.05);
            Shown {
                mass: &m.mass,
                front: base.front,
                seams: still.collect(),
                lines: [
                    format!("{} from {}", m.seed, base.key),
                    size,
                    more,
                    how.join(". "),
                ],
            }
        })
        .collect();
    let title = format!(
        "{}: made from the game's own chunks. Yellow: where two cuts meet. Red: open",
        style.name
    );
    sheet(&title, &made, colours).write(&out.join(format!("{}-made.png", style.key)))?;
    let written = side_by_side(usize::MAX, made.len(), |i| -> Result<()> {
        let [front, above] = LARGE;
        let mut one = Sheet::new(front[0], front[1] + above[1] + LABEL);
        one.paste([0, 0], &made[i].standing(front, colours));
        one.paste([0, front[1]], &made[i].above(above, colours));
        made[i].label(&mut one, [8, front[1] + above[1] + 4], front[0] - 16);
        let file = format!("{}-{}.png", style.key, best[i].seed);
        one.write(&out.join("each").join(file))
    });
    written.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn make_needs_a_style_and_a_folder() {
        let o = parse(words(&[
            "--style",
            "delta-stone",
            "--out",
            "x",
            "--tries",
            "9",
        ]))
        .unwrap();
        assert_eq!(
            (o.style.as_str(), o.count, o.tries),
            ("delta-stone", COUNT, 9)
        );
        assert!(o.pictures && o.plan.is_none() && !o.fresh);
        for bad in [
            &["--out", "x"][..],
            &["--style", "delta-stone"],
            &["--style", "delta-stone", "--out", "x", "--tries", "many"],
            &["temple.yaml", "--style", "delta-stone", "--out", "x"],
        ] {
            assert!(parse(words(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_disc_names_what_is_kept_of_it_and_the_old_goes() {
        let dir = tempfile::tempdir().unwrap();
        let maps = dir.path().join("maps");
        std::fs::create_dir_all(&maps).unwrap();
        let map = maps.join("invented.map");
        std::fs::write(&map, [1u8; 5000]).unwrap();
        let source = MapSource::Folder(maps);
        let style = Style::of_level("invented");
        let recipes = Recipes::built_in().unwrap();
        let cache = dir.path().join("cache");
        let at = || kept_at(&cache, &source, &style, &recipes).unwrap();
        let first = at();
        assert_eq!(first, at());
        let stock = Stock::default();
        keep(&first, &style, &stock).unwrap();
        // Another map of the same name.
        std::fs::write(&map, [2u8; 5000]).unwrap();
        let second = at();
        assert_ne!(first, second);
        keep(&second, &style, &stock).unwrap();
        let bytes = std::fs::read(&second).unwrap();
        assert_eq!(Stock::from_bytes(&bytes), Some(stock));
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);
    }

    #[test]
    fn a_table_lines_its_numbers_up_under_their_names() {
        let row = format!("{:<26}{}", "", numbers(&Judged::default()));
        assert_eq!(row.len(), heads("Made").len());
    }

    #[test]
    fn a_building_is_drawn_on_the_ground_in_its_own_colours() {
        let corner = |position: Vec3| building_kit::Corner {
            position,
            ..Default::default()
        };
        let mut mass = Mass::default();
        let wall = [[-4.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 0.0, 6.0]];
        mass.skins.push(building_chunks::Skin {
            corners: wall.map(corner),
            material: 0,
            object: None,
        });
        let shown = Shown {
            mass: &mass,
            front: [0.0, -1.0],
            seams: Vec::new(),
            lines: Default::default(),
        };
        let colours = [Some([200, 40, 40])];
        let sheet = sheet("Invented", &[shown], &colours);
        let middle = sheet.at(FRONT[0] / 2, HEADER + FRONT[1] / 2);
        assert!(middle[0] > 2 * middle[1], "{middle:?}");
        let ground = sheet.at(FRONT[0] / 2, HEADER + FRONT[1] - 4);
        assert!(ground[2] < ground[0] && ground != SKY, "{ground:?}");
    }
}
