//! `cargo xtask import-check`: the importers over every map of the discs,
//! with no ick and no game built (docs/tools/import-check/import-check.md).
//!
//! It builds the tests of the importer crates that read a disc, tells them
//! where the discs are, runs them side by side and prints what each map's
//! left. `--parts` runs the converters part by part and writes nothing;
//! `--whole` imports each map into a store of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use import_check::Report;

use crate::{git, proc};

const USAGE: &str = "\
cargo xtask import-check [--game halo1|halo3] [--map NAME] [--part NAME]
                         [--parts|--whole] [--jobs N]

  --game   the maps of one game only
  --map    this map only (repeatable, or a,b)
  --part   with the parts: this part only (repeatable, or a,b)
  --parts  the converters, part by part; nothing is written
  --whole  each map imported into a temporary store and read back
  --jobs   tests side by side (default and most for whole imports: 6)

With neither --parts nor --whole: the parts, then the whole imports.";

/// Tests side by side: each holds a map with its shared maps, and a whole
/// import several GB.
const JOBS: usize = 6;
/// The temporary directory of a run is this and the process's number.
const TEMP_PREFIX: &str = "h2-import-check-";
/// Packages no importer may pull in: this command is there so that nobody
/// builds them to test an import.
const NOT_BUILT: [&str; 6] = ["cli", "studio", "boot", "game-core", "live-hle", "live-proto"];

/// A file or folder of `disc/`, and the variable that names it to a test.
struct Disc {
    var: &'static str,
    name: &'static str,
}

struct Game {
    key: &'static str,
    package: &'static str,
    discs: &'static [Disc],
    layers: &'static [Layer],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Layer {
    Parts,
    Whole,
}

impl Layer {
    /// The test target of the importer crate.
    fn target(self) -> &'static str {
        match self {
            Self::Parts => "parts",
            Self::Whole => "whole",
        }
    }
}

const GAMES: &[Game] = &[
    Game {
        key: "halo1",
        package: "h1-import",
        // Halo 2's disc has the campaign's script tables.
        discs: &[
            Disc { var: "H1_ISO", name: "halo1.iso" },
            Disc { var: "H1PC", name: "h1pc" },
            Disc { var: "H1PCCE", name: "h1pcce" },
            Disc { var: "H2_DISC", name: "halo2.iso" },
        ],
        layers: &[Layer::Parts, Layer::Whole],
    },
    Game {
        key: "halo3",
        package: "h3-import",
        discs: &[Disc { var: "H3_ISO", name: "halo3.iso" }, Disc { var: "H3X", name: "h3x" }],
        layers: &[Layer::Parts, Layer::Whole],
    },
];

#[derive(Debug, Default, PartialEq)]
struct Options {
    game: Option<String>,
    maps: BTreeSet<String>,
    parts: BTreeSet<String>,
    layers: Vec<Layer>,
    jobs: usize,
}

fn parse(args: &[String]) -> Result<Options> {
    let mut o = Options { jobs: JOBS, ..Options::default() };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().with_context(|| format!("{arg} needs a value\n\n{USAGE}"));
        let names = |v: String| v.split(',').map(|s| s.trim().to_ascii_lowercase()).collect::<Vec<_>>();
        match arg.as_str() {
            "--game" => o.game = Some(value()?),
            "--map" => o.maps.extend(names(value()?)),
            "--part" => o.parts.extend(names(value()?)),
            "--parts" => o.layers.push(Layer::Parts),
            "--whole" => o.layers.push(Layer::Whole),
            "--jobs" => o.jobs = value()?.parse().ok().filter(|n| *n > 0).context("--jobs needs a number above 0")?,
            _ => bail!("import-check has no {arg}\n\n{USAGE}"),
        }
    }
    if o.layers.is_empty() {
        o.layers = vec![Layer::Parts, Layer::Whole];
    }
    if let Some(game) = &o.game
        && !GAMES.iter().any(|g| g.key == game)
    {
        bail!("no game {game}: {}", GAMES.iter().map(|g| g.key).collect::<Vec<_>>().join(" or "));
    }
    Ok(o)
}

/// One test: its name in the executable, and the report it leaves.
#[derive(Debug, Clone, PartialEq)]
struct Test {
    name: String,
    part: String,
    map: String,
}

/// The tests an executable lists. `structure::map_010_jungle` is the part
/// `structure` of `010_jungle`, `map_010_jungle` with no module a whole import
/// of it, and a test of any other name looks at the list of maps.
fn tests(listing: &str) -> Vec<Test> {
    let named = |name: &str| {
        let (module, function) = name.rsplit_once("::").unwrap_or(("", name));
        let Some(map) = function.strip_prefix("map_") else {
            return Test { name: name.to_owned(), part: "maps".into(), map: "all".into() };
        };
        let part = if module.is_empty() { "whole" } else { module };
        Test { name: name.to_owned(), part: part.to_owned(), map: map.to_owned() }
    };
    listing.lines().filter_map(|l| l.strip_suffix(": test")).map(named).collect()
}

fn wanted(o: &Options, layer: Layer, t: &Test) -> bool {
    (o.maps.is_empty() || o.maps.contains(&t.map)) && (layer == Layer::Whole || o.parts.is_empty() || o.parts.contains(&t.part))
}

pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return Ok(0);
    }
    let o = parse(args)?;
    let started = Instant::now();
    remove_leftovers();
    let temp = Temp::new()?;
    let logs = root.join("target/import-check");
    std::fs::create_dir_all(&logs)?;
    let mut all = Vec::new();
    let mut missing = Vec::new();
    let mut unknown = o.maps.clone();
    for game in GAMES.iter().filter(|g| o.game.as_ref().is_none_or(|k| k == g.key)) {
        let vars = match sources(root, game) {
            Ok(vars) => vars,
            Err(why) => {
                println!("{}: NOT CHECKED: {}", game.key, why.join("; "));
                missing.push(game.key);
                continue;
            }
        };
        closed(root, game)?;
        let layers: Vec<Layer> = game.layers.iter().copied().filter(|l| o.layers.contains(l)).collect();
        let built = Instant::now();
        let exes = build(root, game, &layers)?;
        println!("{}: built in {:.0} s", game.key, built.elapsed().as_secs_f64());
        for layer in layers {
            let exe = exes.get(layer.target()).with_context(|| format!("cargo built no {} test of {}", layer.target(), game.package))?;
            let (ok, listing) = list(exe)?;
            anyhow::ensure!(ok, "{} lists no tests", exe.display());
            let tests: Vec<Test> = tests(&listing).into_iter().filter(|t| wanted(&o, layer, t)).collect();
            tests.iter().for_each(|t| {
                unknown.remove(&t.map);
            });
            let runner = Runner { root, game: game.key, layer, exe, vars: &vars, temp: &temp.0, logs: &logs, jobs: o.jobs };
            all.extend(runner.run(&tests)?);
        }
    }
    if !unknown.is_empty() && missing.is_empty() {
        bail!("no test of a map {}", unknown.into_iter().collect::<Vec<_>>().join(", "));
    }
    let failed = summary(&all, started.elapsed());
    std::fs::write(logs.join("new-faults.toml"), new_faults(&all))?;
    if failed > 0 {
        println!("new faults, as entries of a list of known ones: {}", logs.join("new-faults.toml").display());
    }
    for game in &missing {
        println!("{game} was not checked: its disc is missing");
    }
    Ok(i32::from(failed > 0 || !missing.is_empty() || all.is_empty()))
}

/// The variables a game's tests read, or everything that is missing.
fn sources(root: &Path, game: &Game) -> std::result::Result<Vec<(&'static str, OsString)>, Vec<String>> {
    let set = |var: &str| std::env::var_os(var).filter(|v| !v.is_empty());
    let dir = git::disc_dir(root);
    let mut vars = Vec::new();
    let mut missing = Vec::new();
    for disc in game.discs {
        let path = set(disc.var).map(PathBuf::from).or_else(|| dir.as_ref().map(|d| d.join(disc.name)));
        match path {
            Some(p) if p.exists() => vars.push((disc.var, p.into_os_string())),
            _ => missing.push(format!("no disc/{}: put it there or set {}", disc.name, disc.var)),
        }
    }
    // As `content::store::default_data_root` finds it.
    let data = set("H2_DATA").map(PathBuf::from).or_else(|| host_dirs::data().map(|d| d.join("data")));
    match set("H2_TAGS").map(PathBuf::from).or_else(|| data.map(|d| d.join("tags"))) {
        Some(tags) if tags.join("extract.toml").is_file() => vars.push(("H2_TAGS", tags.into_os_string())),
        _ => missing.push("Halo 2 is not extracted: run h2 tags extract or set H2_TAGS".into()),
    }
    if missing.is_empty() { Ok(vars) } else { Err(missing) }
}

/// Refuses a game whose importer has come to build the game, Live or ick.
/// Cargo answers, with the features the tests are built with: a crate can
/// name another it takes only under a feature.
fn closed(root: &Path, game: &Game) -> Result<()> {
    let mut c = proc::cargo(root);
    c.args(["tree", "--offline", "--locked", "-p", game.package, "-e", "normal,build,dev", "--prefix", "none", "--format", "{p}"]);
    let (ok, out) = proc::output(&mut c)?;
    if !ok {
        bail!("cargo tree of {} failed", game.package);
    }
    let built = crates_of(&out);
    let heavy: Vec<&str> = built.iter().copied().filter(|p| NOT_BUILT.contains(p) || p.starts_with("studio-")).collect();
    if heavy.is_empty() {
        println!("{}: {} crates, neither ick nor the game nor Live among them", game.key, built.len());
        return Ok(());
    }
    bail!("{} builds {}: an importer must not", game.package, heavy.join(", "))
}

/// The crates `cargo tree` lists as `name version`, one to a line, each once.
fn crates_of(tree: &str) -> BTreeSet<&str> {
    tree.lines().filter_map(|l| l.split_whitespace().next()).collect()
}

/// Builds the test executables of `layers`, optimised: a conversion at
/// `opt-level = 0` takes many times as long. By target name.
fn build(root: &Path, game: &Game, layers: &[Layer]) -> Result<BTreeMap<String, PathBuf>> {
    let mut c = proc::cargo(root);
    c.args(["test", "--locked", "--profile", "play", "--no-run", "--message-format=json-render-diagnostics", "-p", game.package]);
    for layer in layers {
        c.args(["--test", layer.target()]);
    }
    println!("$ {}", proc::show(&c));
    let (ok, out) = proc::output(&mut c)?;
    if !ok {
        bail!("{} did not build", game.package);
    }
    Ok(executables(&out))
}

/// The test executables cargo's messages name, by target.
fn executables(messages: &str) -> BTreeMap<String, PathBuf> {
    messages
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["kind"][0] == "test")
        .filter_map(|m| Some((m["target"]["name"].as_str()?.to_owned(), m["executable"].as_str()?.into())))
        .collect()
}

fn list(exe: &Path) -> Result<(bool, String)> {
    proc::output(std::process::Command::new(exe).args(["--list", "--ignored", "--format", "terse"]))
}

struct Runner<'a> {
    root: &'a Path,
    game: &'static str,
    layer: Layer,
    exe: &'a Path,
    vars: &'a [(&'static str, OsString)],
    temp: &'a Path,
    logs: &'a Path,
    jobs: usize,
}

impl Runner<'_> {
    /// Runs `tests`, printing each as it ends. The parts share a process, so
    /// the discs' index is read once; a whole import has one of its own, as
    /// its memory is given back when it ends.
    fn run(&self, tests: &[Test]) -> Result<Vec<Report>> {
        if tests.is_empty() {
            return Ok(Vec::new());
        }
        let (batches, at_once) = match self.layer {
            Layer::Parts => (vec![tests.to_vec()], 1),
            Layer::Whole => (tests.iter().map(|t| vec![t.clone()]).collect(), self.jobs.min(JOBS)),
        };
        let _ = std::fs::remove_file(self.log());
        let started = Instant::now();
        println!("{} {}: {} test(s)", self.game, self.layer.target(), tests.len());
        let mut reports = self.batches(batches, at_once)?;
        // A process that ended early took the tests beside the guilty one
        // with it: each of them again, alone.
        let lost: Vec<Vec<Test>> = missing(tests, &reports).into_iter().map(|t| vec![t]).collect();
        if !lost.is_empty() && self.layer == Layer::Parts {
            println!("{} test(s) did not finish: each again by itself", lost.len());
            reports.extend(self.batches(lost, 1)?);
        }
        for t in missing(tests, &reports) {
            let log = self.log();
            reports.push(Report {
                game: self.game.into(),
                part: t.part,
                map: t.map,
                new: vec![format!("the test did not finish: the end of {}", log.display())],
                ..Report::default()
            });
        }
        println!("{} {}: {:.0} s", self.game, self.layer.target(), started.elapsed().as_secs_f64());
        Ok(reports)
    }

    fn batches(&self, batches: Vec<Vec<Test>>, at_once: usize) -> Result<Vec<Report>> {
        let dir = self.temp.join("reports");
        std::fs::create_dir_all(&dir)?;
        let mut waiting = batches.into_iter();
        let mut running: Vec<Child> = Vec::new();
        let mut reports = Vec::new();
        loop {
            while running.len() < at_once
                && let Some(batch) = waiting.next()
            {
                running.push(self.spawn(&batch, &dir)?);
            }
            let ended = running.is_empty();
            let mut left = Vec::new();
            for mut child in running {
                if child.try_wait()?.is_none() {
                    left.push(child);
                }
            }
            running = left;
            for report in collect(&dir)? {
                println!("  {}", line(&report));
                reports.push(report);
            }
            if ended {
                return Ok(reports);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// What the tests print themselves, for a fault that needs more.
    fn log(&self) -> PathBuf {
        self.logs.join(format!("{}.{}.log", self.game, self.layer.target()))
    }

    fn spawn(&self, batch: &[Test], dir: &Path) -> Result<Child> {
        let log = self.log();
        let log = File::options().create(true).append(true).open(&log).with_context(|| log.display().to_string())?;
        std::process::Command::new(self.exe)
            .current_dir(self.root)
            .args(["--ignored", "--exact", "--test-threads", &self.jobs.to_string()])
            .args(batch.iter().map(|t| &t.name))
            .envs(self.vars.iter().map(|(k, v)| (k, v)))
            .env(import_check::REPORT_VAR, dir)
            .env(import_check::store::DIR_VAR, self.temp)
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .with_context(|| format!("could not start {}", self.exe.display()))
    }
}

/// The tests with no report.
fn missing(tests: &[Test], reports: &[Report]) -> Vec<Test> {
    tests.iter().filter(|t| !reports.iter().any(|r| r.part == t.part && r.map == t.map)).cloned().collect()
}

/// Takes the reports written since the last time.
fn collect(dir: &Path) -> Result<Vec<Report>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        // One still being written has a name that starts with a dot.
        if path.extension().is_none_or(|e| e != "txt") || path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
            continue;
        }
        let text = std::fs::read_to_string(&path)?;
        out.push(Report::parse(&text).with_context(|| format!("{} does not read", path.display()))?);
        std::fs::remove_file(&path)?;
    }
    Ok(out)
}

fn line(r: &Report) -> String {
    let result = if r.passed() { "ok" } else { "FAILED" };
    let mut faults = Vec::new();
    for (count, what) in [(r.new.len(), "new"), (r.known.len(), "known"), (r.gone.len(), "gone")] {
        if count > 0 {
            faults.push(format!("{count} {what}"));
        }
    }
    format!("{:<6} {:<12} {:<18} {:>6.1} s  {}", result, r.part, r.map, r.seconds, faults.join(", ")).trim_end().to_owned()
}

/// Prints one line a map with its faults beneath, then the counts. The
/// number of tests that failed.
fn summary(reports: &[Report], took: Duration) -> usize {
    let mut maps: BTreeMap<(&str, &str), Vec<&Report>> = BTreeMap::new();
    for r in reports {
        maps.entry((r.game.as_str(), r.map.as_str())).or_default().push(r);
    }
    println!();
    for ((game, map), of) in &maps {
        let failed: Vec<&str> = of.iter().filter(|r| !r.passed()).map(|r| r.part.as_str()).collect();
        let known: usize = of.iter().map(|r| r.known.len()).sum();
        let known = if known > 0 { format!(", {known} known fault(s)") } else { String::new() };
        if failed.is_empty() {
            println!("{game} {map}: ok ({} part(s){known})", of.len());
            continue;
        }
        println!("{game} {map}: FAILED in {} of {} part(s){known}", failed.join(", "), of.len());
        for r in of {
            r.new.iter().for_each(|w| println!("    {}: {w}", r.part));
            r.gone.iter().for_each(|w| println!("    {}: known and gone, take it off the list: {w}", r.part));
        }
    }
    let failed = reports.iter().filter(|r| !r.passed()).count();
    let count = |of: fn(&Report) -> usize| reports.iter().map(of).sum::<usize>();
    println!(
        "\n{} map(s), {} test(s), {failed} failed: {} new fault(s), {} known, {} gone; {:.0} s",
        maps.len(),
        reports.len(),
        count(|r| r.new.len()),
        count(|r| r.known.len()),
        count(|r| r.gone.len()),
        took.as_secs_f64()
    );
    failed
}

/// The new faults as entries of a crate's `tests/known.toml`, their reasons
/// left to write: the list refuses one with none.
fn new_faults(reports: &[Report]) -> String {
    let mut by: BTreeMap<(&str, &str, &str), Vec<&str>> = BTreeMap::new();
    for r in reports {
        for fault in &r.new {
            by.entry((r.game.as_str(), r.part.as_str(), fault.as_str())).or_default().push(&r.map);
        }
    }
    by.into_iter()
        .map(|((game, part, fault), maps)| {
            format!("# {game}\n[[known]]\npart = {part:?}\nmaps = {maps:?}\nfault = {}\nreason = \"\"\n\n", toml::Value::from(fault))
        })
        .collect()
}

/// A run's temporary directory, removed with it.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("{TEMP_PREFIX}{}", std::process::id()));
        std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
        Ok(Self(dir))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("xtask: {} not removed: {e}", self.0.display());
        }
    }
}

/// Removes what a run that was stopped left behind: a directory of this
/// command's own whose process is gone.
fn remove_leftovers() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_prefix(TEMP_PREFIX)).and_then(|p| p.parse::<u32>().ok()) else { continue };
        let running = std::process::Command::new("ps").args(["-p", &pid.to_string()]).output().map_or(true, |o| o.status.success());
        if running {
            continue;
        }
        println!("removing {}, left by a run that was stopped", entry.path().display());
        if let Err(e) = std::fs::remove_dir_all(entry.path()) {
            eprintln!("xtask: {} not removed: {e}", entry.path().display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_options_narrow_the_run() {
        let o = parse(&args("--game halo3 --map Guardian,010_jungle --part structure --parts --jobs 2")).unwrap();
        assert_eq!((o.game.as_deref(), o.jobs, o.layers.clone()), (Some("halo3"), 2, vec![Layer::Parts]));
        let listing = "structure::map_guardian: test\nsounds::map_guardian: test\nstructure::map_chill: test\nevery_map_of_the_disc_has_a_test: test\n\n4 tests, 0 benchmarks\n";
        let picked: Vec<_> = tests(listing).into_iter().filter(|t| wanted(&o, Layer::Parts, t)).collect();
        assert_eq!(picked, [Test { name: "structure::map_guardian".into(), part: "structure".into(), map: "guardian".into() }]);
        let whole = tests("map_010_jungle: test\nkept::map_chillout: test\n");
        assert_eq!((whole[0].part.as_str(), whole[0].map.as_str()), ("whole", "010_jungle"));
        assert_eq!((whole[1].part.as_str(), whole[1].map.as_str()), ("kept", "chillout"));
        assert!(wanted(&o, Layer::Whole, &whole[0]));
        assert_eq!(parse(&[]).unwrap().layers, [Layer::Parts, Layer::Whole]);
        for wrong in ["--game halo9", "--jobs 0", "--map", "--fast"] {
            assert!(parse(&args(wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_crate_of_the_tree_counts_once() {
        let tree = "h3-import v0.1.0 (/r/crates/games/h3-import)\nserde v1.0.1\nserde v1.0.1 (*)\n\nserde_derive v1.0.1 (proc-macro)\n";
        assert_eq!(crates_of(tree).into_iter().collect::<Vec<_>>(), ["h3-import", "serde", "serde_derive"]);
    }

    #[test]
    fn the_executables_are_the_tests_of_cargos_messages() {
        let out = concat!(
            r#"{"reason":"compiler-artifact","target":{"kind":["lib"],"name":"h3_import"},"executable":null}"#, "\n",
            r#"{"reason":"compiler-artifact","target":{"kind":["test"],"name":"parts"},"executable":"/t/parts-1"}"#, "\n",
            r#"{"reason":"build-finished","success":true}"#, "\n",
        );
        assert_eq!(executables(out), BTreeMap::from([("parts".to_owned(), PathBuf::from("/t/parts-1"))]));
    }

    #[test]
    fn a_new_fault_is_written_for_the_list_with_its_reason_to_fill_in() {
        let of = |map: &str| Report { game: "halo3".into(), part: "structure".into(), map: map.into(), new: vec![r#"a\b "c""#.into()], ..Report::default() };
        let text = new_faults(&[of("chill"), of("shrine")]);
        assert!(import_check::Known::parse(&text).unwrap_err().contains("no reason"), "{text}");
        let known = import_check::Known::parse(&text.replace("reason = \"\"", "reason = \"the disc\"")).unwrap();
        assert_eq!((known.entries.len(), known.entries[0].maps.len()), (1, 2));
        assert_eq!(known.entries[0].fault, r#"a\b "c""#);
    }

    #[test]
    fn a_test_with_no_report_is_named() {
        let all = tests("structure::map_a: test\nstructure::map_b: test\n");
        let done = Report { part: "structure".into(), map: "a".into(), ..Report::default() };
        assert_eq!(missing(&all, &[done]), all[1..]);
    }
}
