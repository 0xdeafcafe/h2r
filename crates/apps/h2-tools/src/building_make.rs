//! `h2 building make --style KEY --out DIR`: new buildings from a style's own
//! whole structures (docs/tools/building-chunks/building-chunks.md, "How it works"). It finds
//! and cuts the structures as `h2 structures` does, tries many buildings,
//! and writes the best, each with its picture and its file, and a report
//! that holds them against the game's. The pictures are the game's own
//! geometry: the folder must be outside the Git checkout.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use building_chunks::card::Card;
use building_chunks::chunk::faces;
use building_chunks::grow::Miss;
use building_chunks::step::unmet;
use building_chunks::{Axis, Chunk, Class, Judged, Made, Mass, Picked, Styled, Wish};
use building_kit::geom::Vec3;
use building_kit::picture::{Pane, Rgb};
use building_kit::{Plan, Style};
use level_read::chunks::Ready;
use level_read::side_by_side;

use super::building_cmd::{self, HELP};
use super::building_hand;
use super::building_sheet::Sheet;

/// Buildings kept, and tried, unless asked otherwise.
const COUNT: usize = 12;
const TRIES: usize = 4000;
/// Metres to a unit.
const METRES: f32 = 3.048;

const INK: Rgb = [236, 236, 232];
const FAINT: Rgb = [160, 164, 170];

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
    /// Try what is changed by hand as well.
    by_hand: bool,
    /// Make these, and not the other.
    class: Class,
}

impl Opts {
    /// What the files of a run are called.
    fn stem(&self, style: &Style) -> String {
        match self.class {
            Class::Building => style.key.clone(),
            Class::Spire => format!("{}-spires", style.key),
        }
    }
}

fn many(class: Class) -> &'static str {
    match class {
        Class::Building => "buildings",
        Class::Spire => "spires",
    }
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let (mut style, mut out, mut disc, mut plan) = (None, None, None, None);
    let (mut count, mut tries, mut pictures) = (COUNT, TRIES, true);
    let (mut fresh, mut by_hand, mut class) = (false, false, Class::Building);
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
            "--by-hand" => by_hand = true,
            "--spires" => class = Class::Spire,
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
        by_hand,
        class,
    })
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
    let cache = agent_proto::cache_dir();
    let ready = Ready::open(&cache, &source, style, o.fresh)?;
    let styled = &ready.styled;
    let opened = start.elapsed().as_secs_f32();

    let tried = ready.attempts_of(o.class, 1, o.tries, &wish, usize::MAX);
    let mut misses: BTreeMap<Miss, usize> = BTreeMap::new();
    let mut good = Vec::new();
    let mut from: BTreeMap<usize, Came> = BTreeMap::new();
    for (seed, t) in (1..).zip(tried) {
        if let Err(miss) = &t {
            *misses.entry(*miss).or_default() += 1;
        }
        if let Some(base) = styled.begins(o.class, seed) {
            let came = from.entry(base).or_default();
            match &t {
                Ok(_) => came.made += 1,
                Err(miss) => *came.misses.entry(*miss).or_default() += 1,
            }
        }
        good.extend(t);
    }
    let kept = good.len();
    let joined = good.iter().filter(|m| styled.is_joined(m)).count();
    let picked = styled.pick(good, o.count);
    let short = short(&picked, o.count, o.class);
    let built = start.elapsed().as_secs_f32();

    let mut report = format!("{}\n", style.name);
    for note in &ready.notes {
        let _ = writeln!(report, "  {note}");
    }
    let _ = writeln!(
        report,
        "structures ready in {opened:.1} s, {} tried in {:.1} s\n",
        o.tries,
        built - opened
    );
    report += &of_the_game(styled);
    let _ = writeln!(
        report,
        "\n{} tried, {kept} closed and new, {joined} of them of different structures joined",
        o.tries
    );
    for (miss, n) in &misses {
        let _ = writeln!(report, "  {n:>5}  {}", miss.says());
    }
    let _ = writeln!(
        report,
        "\n{} {} shown; {} left out as near twins of one shown or of the game's own, {} since two that began as that structure are shown",
        picked.best.len(),
        many(o.class),
        picked.twins,
        picked.over
    );
    if let Some(says) = &short {
        let _ = writeln!(report, "{says}");
    }
    if o.class == Class::Building && !styled.wants_a_front() {
        report += "None of its structures has a front, so none is asked of these\n";
    }
    report += &by_source(styled, o.class, &from, &picked);
    let best = picked.best;
    report += &made_here(styled, &best);
    if o.by_hand {
        let start = Instant::now();
        let tried = building_hand::report(&o.out, style, styled, &ready.colours, o.pictures)?;
        report += &tried;
        let _ = writeln!(report, "in {:.1} s", start.elapsed().as_secs_f32());
    }
    let stem = o.stem(style);
    std::fs::write(o.out.join(format!("{stem}-made.txt")), &report)?;
    print!("{report}");

    for m in &best {
        let form = styled.form(m, &style.key).to_yaml()?;
        let file = o.out.join("each").join(format!("{stem}-{}.yaml", m.seed));
        std::fs::write(file, form)?;
    }
    if o.pictures {
        let start = Instant::now();
        let title = short.map_or(String::new(), |s| format!(". {s}"));
        let names = [stem.as_str(), title.as_str()];
        draw(&o.out, style, o.class, names, styled, &best, &ready.colours)?;
        println!("Drawn in {:.1} s", start.elapsed().as_secs_f32());
    }
    println!("Written to {}", o.out.display());
    Ok(())
}

/// What came of beginning from one structure.
#[derive(Default)]
struct Came {
    made: usize,
    misses: BTreeMap<Miss, usize>,
}

/// Each structure of a style, and why it gave what it did.
fn by_source(
    styled: &Styled,
    class: Class,
    from: &BTreeMap<usize, Came>,
    picked: &Picked,
) -> String {
    let mut out = "\nWhat came of each structure\n".to_string();
    let mut none: Vec<String> = Vec::new();
    for (i, s) in styled.sources.iter().enumerate() {
        let judged = &styled.studies[i].judged;
        let Some(came) = from.get(&i) else {
            let why = match styled.class(i) {
                Err(says) => says.to_string(),
                Ok(Class::Spire) if class == Class::Building => "a spire".into(),
                Ok(Class::Building) if class == Class::Spire => "no spire".into(),
                Ok(_) if s.backdrop => "only made to be seen from afar".into(),
                Ok(_) => {
                    let apart = judged.parted(styled.band.apart);
                    apart.unwrap_or_else(|| "too many triangles, or its turn never came".into())
                }
            };
            none.push(format!("  {}: {why}", s.key));
            continue;
        };
        let missed: usize = came.misses.values().sum();
        let _ = write!(
            out,
            "  {}: {} tried, {} made",
            s.key,
            came.made + missed,
            came.made
        );
        if came.made > 0 {
            let shown = picked.best.iter().filter(|m| m.base == i).count();
            let [twins, over] = picked.left.get(&i).copied().unwrap_or_default();
            let past = came.made.saturating_sub(shown + twins + over);
            let _ = write!(
                out,
                " ({shown} shown, {twins} near twins, {over} over two of one structure, {past} not needed)"
            );
        }
        // The most common first.
        let mut misses: Vec<(&Miss, &usize)> = came.misses.iter().collect();
        misses.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let misses = misses.iter().map(|(m, n)| format!("{n} {}", m.says()));
        let misses: Vec<String> = misses.collect();
        if !misses.is_empty() {
            let _ = write!(out, "; {}", misses.join(", "));
        }
        let mut begins: Vec<String> = Vec::new();
        if judged.holes > 0.0 {
            let joints: Vec<&str> = s.joints.iter().map(|j| j.name.as_str()).collect();
            let at = if joints.is_empty() {
                String::new()
            } else {
                format!(", with {}", joints.join(", "))
            };
            begins.push(format!("{:.1} units open{at}", judged.holes));
        }
        if judged.hanging > 0.0 {
            begins.push(format!("{:.1} units of foot in the air", judged.hanging));
        }
        if class == Class::Building && !judged.is_entered() {
            begins.push("no way in".into());
        }
        if !begins.is_empty() {
            let _ = write!(out, ". It begins with {}", begins.join(" and "));
        }
        out.push('\n');
    }
    if !none.is_empty() {
        let _ = writeln!(out, "Nothing is begun from these\n{}", none.join("\n"));
    }
    out
}

/// What a run says when it shows fewer than it was asked for.
fn short(picked: &Picked, count: usize, class: Class) -> Option<String> {
    let (is, many) = (picked.best.len(), many(class));
    (is < count).then(|| match is {
        0 => format!("No {many} worth showing, of {count} asked for"),
        _ => format!("Only {is} of the {count} {many} asked for: the rest are too alike"),
    })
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
        "{:>18}{:>7}{:>6.0}%{:>8.1}{:>5}{:>7.0}%{:>6}{:>8}{:>8.0}{:>7}{:>11}{:>6}{:>6.0}%{:>6.1}{:>8.1}{:>6.0}%{:>6.0}%",
        metres(j.size),
        j.faces,
        100.0 * j.depth,
        j.breaks,
        j.ways,
        100.0 * j.leaning,
        j.doors,
        j.openings - j.doors,
        j.inside * METRES * METRES,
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
        "{what:<26}{:>18}{:>7}{:>7}{:>8}{:>5}{:>8}{:>6}{:>8}{:>8}{:>7}{:>11}{:>6}{:>7}{:>6}{:>8}{:>7}{:>7}",
        "size",
        "faces",
        "depth",
        "corners",
        "ways",
        "leaning",
        "doors",
        "windows",
        "inside",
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
        if s.is_shut() {
            why.push("its joints closed off".into());
        }
        if s.hangs {
            why.push("met no ground".into());
        }
        if s.cliff {
            why.push("stood on a cliff".into());
        }
        if s.plinth > 0.0 {
            why.push(format!("on a plinth up to {:.1} m high", s.plinth * METRES));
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
        let used = match (styled.weight(i), styled.class(i)) {
            (_, Err(says)) => {
                why.insert(0, says.into());
                "no"
            }
            (w, _) if w <= 0.0 => "no",
            (_, Ok(Class::Spire)) => "spires",
            (w, _) if w >= 1.0 => "yes",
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
        return String::new();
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
pub(super) struct Shown<'a> {
    pub(super) mass: &'a Mass,
    pub(super) front: [f32; 2],
    pub(super) seams: Vec<(Axis, f32)>,
    pub(super) lines: [String; 4],
}

impl Shown<'_> {
    /// From its front, and from higher up.
    fn drawn(&self, sizes: [[usize; 2]; 2], colours: &[Option<Rgb>]) -> [Pane; 2] {
        let card = Card {
            mass: self.mass,
            front: self.front,
            colours,
        };
        [card.standing(sizes[0]), card.above(sizes[1], &self.seams)]
    }

    fn label(&self, sheet: &mut Sheet, at: [usize; 2], width: usize) {
        let [name, size, how, more] = &self.lines;
        sheet.text(at, width, 2, INK, name);
        for (i, line) in [size, how, more].into_iter().enumerate() {
            sheet.text([at[0], at[1] + 20 + 12 * i], width, 1, FAINT, line);
        }
    }
}

pub(super) fn sheet(title: &str, shown: &[Shown], colours: &[Option<Rgb>]) -> Sheet {
    let cell = [FRONT[0] + ABOVE[0] + 12, FRONT[1] + LABEL];
    let rows = shown.len().div_ceil(COLUMNS);
    let wide = COLUMNS * cell[0];
    let mut out = Sheet::new(wide, HEADER + rows * cell[1]);
    out.text([8, 8], wide - 16, 2, INK, title);
    let panes = side_by_side(usize::MAX, shown.len(), |i| {
        shown[i].drawn([FRONT, ABOVE], colours)
    });
    for (i, (s, [front, above])) in shown.iter().zip(&panes).enumerate() {
        let at = [i % COLUMNS * cell[0], HEADER + i / COLUMNS * cell[1]];
        out.paste(at, front);
        out.paste([at[0] + FRONT[0], at[1]], above);
        s.label(&mut out, [at[0] + 6, at[1] + FRONT[1] + 4], cell[0] - 12);
    }
    out
}

/// What a building measures, in two lines for under its picture.
pub(super) fn told(j: &Judged) -> [String; 2] {
    [
        format!("{}, {} triangles", metres(j.size), j.faces),
        format!(
            "{:.0}% of its outside has depth, {:.1} skyline corners in 10 m, faces {} ways, {:.0}% leans, {} doors, {} windows, {:.0} sq m to walk into, {:.1} units open",
            100.0 * j.depth,
            j.breaks,
            j.ways,
            100.0 * j.leaning,
            j.doors,
            j.openings - j.doors,
            j.inside * METRES * METRES,
            j.holes + j.hanging
        ),
    ]
}

fn draw(
    out: &Path,
    style: &Style,
    class: Class,
    [stem, short]: [&str; 2],
    styled: &Styled,
    best: &[Made],
    colours: &[Option<Rgb>],
) -> Result<()> {
    let mut own: Vec<usize> = (0..styled.sources.len())
        .filter(|i| !styled.sources[*i].is_shut())
        .collect();
    // What buildings are begun from first, then the largest.
    own.sort_by(|a, b| {
        let area = |i: usize| styled.sources[i].mass.area();
        let good = |i: usize| styled.class(i) == Ok(class) && styled.weight(i) > 0.0;
        let begun = |i: usize| (good(i), good(i) && styled.weight(i) >= 1.0);
        begun(*b)
            .cmp(&begun(*a))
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
    sheet(&title, &of_game, colours).write(&out.join(format!("{stem}-game.png")))?;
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
            let across = m.seams.iter().filter(|s| s.block.is_none());
            let seams = across.map(|s| (s.axis, s.at));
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
        "{}: {} made from the game's own chunks. Yellow: where two cuts meet. Red: open{short}",
        style.name,
        many(class)
    );
    sheet(&title, &made, colours).write(&out.join(format!("{stem}-made.png")))?;
    let written = side_by_side(usize::MAX, made.len(), |i| -> Result<()> {
        let [front, above] = LARGE;
        let mut one = Sheet::new(front[0], front[1] + above[1] + LABEL);
        let [before, higher] = made[i].drawn(LARGE, colours);
        one.paste([0, 0], &before);
        one.paste([0, front[1]], &higher);
        made[i].label(&mut one, [8, front[1] + above[1] + 4], front[0] - 16);
        let file = format!("{stem}-{}.png", best[i].seed);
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
        assert_eq!(o.class, Class::Building);
        let style = Style::new("invented", "Invented", &["invented"], &[]);
        assert_eq!(o.stem(&style), "invented");
        let o = parse(words(&["--style", "x", "--out", "x", "--spires"])).unwrap();
        assert_eq!(o.stem(&style), "invented-spires");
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
    fn a_run_with_too_few_says_so() {
        let none = Picked::default();
        let says = short(&none, 12, Class::Building).unwrap();
        assert!(says.starts_with("No buildings"), "{says}");
        assert_eq!(short(&none, 0, Class::Spire), None);
    }

    #[test]
    fn a_table_lines_its_numbers_up_under_their_names() {
        let row = format!("{:<26}{}", "", numbers(&Judged::default()));
        assert_eq!(row.len(), heads("Made").len());
    }
}
