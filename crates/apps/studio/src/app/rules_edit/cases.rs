//! The open script's scenarios, run on the fake game
//! (docs/apps/studio/design/game-types.md, "Scenarios"): the built-in
//! script's own (`rules::builtin::scenarios`), and the files kept for it in
//! `scenarios/` beside its file, named for it
//! (`my_mode_steal.json` is `my_mode.rules`'s). A run passes when it comes
//! out as the scenario expects (`rules::expect`).

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hostfs::{self as fs, PathExt};
use rules::builtin;
use rules::expect::{self, Expect, Miss};
use rules::scenario::{CallLog, RunResult, Scenario};
use rules::sim;
use rules::workbench::RunError;

use super::{EXTENSION, RulesEditor, declared_name};

mod score;
pub(crate) use score::ScoreFix;

/// The folder beside a script that holds its scenarios.
pub const FOLDER: &str = "scenarios";
/// A kept match lasts at most this many seconds of play.
pub const KEPT_SECONDS: u32 = 60;

/// Where a scenario comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The built-in script's own, compiled in.
    Builtin(&'static str),
    File(PathBuf),
}

/// One scenario of the script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    /// Its file's stem.
    pub name: String,
    pub from: Origin,
}

/// How a scenario came out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed(Vec<Miss>),
    /// It did not run, and why: the script does not build, the file is no
    /// scenario, or its map fails the script's labels.
    Refused(String),
}

/// A scenario's last run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseRun {
    pub outcome: Outcome,
    /// How the run ended, in a sentence. Empty when it did not run.
    pub ended: String,
    /// The run as `h2 rules run --trace` prints it.
    pub printout: String,
    pub ticks: usize,
    pub calls: usize,
    /// Whether the scenario says what must come of it. One that does not
    /// passes when the script makes no error.
    pub expects: bool,
    /// The actual inputs of this run, even after its file changes.
    pub(crate) scenario: Option<Arc<Scenario>>,
    /// Tick and zero-based trace line of each illustrated call.
    pub(crate) timeline: Vec<(u32, usize, CallLog)>,
    fix: Option<ScoreFix>,
    /// The text it ran.
    of: u64,
}

impl CaseRun {
    fn refused(why: String, of: u64) -> Self {
        CaseRun {
            outcome: Outcome::Refused(why),
            ended: String::new(),
            printout: String::new(),
            ticks: 0,
            calls: 0,
            expects: false,
            scenario: None,
            timeline: Vec::new(),
            fix: None,
            of,
        }
    }

    pub fn passed(&self) -> bool {
        self.outcome == Outcome::Passed
    }
}

/// The scenarios listed and what came of them.
#[derive(Clone, Debug, Default)]
pub struct Cases {
    /// The file and name the list was read for.
    of: Option<(Option<PathBuf>, Option<String>)>,
    list: Vec<Case>,
    runs: BTreeMap<String, CaseRun>,
}

impl Cases {
    pub fn run_of(&self, name: &str) -> Option<&CaseRun> {
        self.runs.get(name)
    }

    pub fn ran(&self) -> usize {
        self.runs.len()
    }

    /// How many of those run did not pass.
    pub fn failed(&self) -> usize {
        self.runs.values().filter(|r| !r.passed()).count()
    }
}

fn why(e: RunError) -> String {
    match e {
        RunError::Script(problems) => problems.first().map_or_else(|| "the script does not build".to_owned(), |p| p.message.clone()),
        RunError::Scenario(why) => why,
        RunError::Map(problems) => problems.join("; "),
    }
}

fn hash(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn stem(path: &Path) -> Option<&str> {
    path.file_stem()?.to_str()
}

fn files_in(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<PathBuf> =
        read.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == extension)).collect();
    out.sort();
    out
}

/// The scenario files kept for the script at `path`.
fn files_of(path: &Path) -> Vec<Case> {
    let (Some(dir), Some(own)) = (path.parent(), stem(path)) else { return Vec::new() };
    let mut scripts = files_in(dir, EXTENSION);
    // A script saved under a new name is listed before its file is.
    if !scripts.iter().any(|p| p == path) {
        scripts.push(path.to_path_buf());
    }
    let scripts: Vec<&str> = scripts.iter().filter_map(|p| stem(p)).collect();
    files_in(&dir.join(FOLDER), "json")
        .into_iter()
        .filter_map(|file| {
            let name = stem(&file)?.to_owned();
            (builtin::owner(&name, &scripts) == Some(own)).then_some(Case { name, from: Origin::File(file) })
        })
        .collect()
}

fn timeline(run: &RunResult) -> Vec<(u32, usize, CallLog)> {
    let mut items = Vec::new();
    let mut line = 0;
    for tick in &run.ticks {
        // RunResult::printout(true) prints the tick, its events, then calls.
        line += 1 + tick.fired.len();
        for call in &tick.calls {
            if matches!(call.entry, "spawn_objective" | "reset_objective" | "score") {
                items.push((tick.tick, line, call.clone()));
            }
            line += 1;
        }
    }
    items
}

fn run(src: &str, case: &Case) -> CaseRun {
    let of = hash(src);
    let (json, printed) = match &case.from {
        Origin::Builtin(json) => ((*json).to_owned(), None),
        Origin::File(path) => match fs::read_to_string(path) {
            Ok(json) => (json, fs::read_to_string(path.with_extension("expected")).ok()),
            Err(e) => return CaseRun::refused(format!("{}: {e}", path.display()), of),
        },
    };
    let scenario: Scenario = match serde_json::from_str(&json) {
        Ok(s) => s,
        Err(e) => return CaseRun::refused(format!("it is no scenario: {e}"), of),
    };
    let tested = match expect::test(src, &scenario) {
        Ok(t) => t,
        Err(e) => return CaseRun::refused(e, of),
    };
    let scenario = Arc::new(scenario);
    let fix = score::propose(src, case, &scenario, &tested);
    let printout = tested.run.printout(true);
    let mut misses = tested.misses;
    let printed = printed.filter(|_| scenario.expect.is_none());
    if misses.is_empty()
        && let Some(want) = &printed
    {
        misses.extend(expect::differs(&printout, want));
    }
    CaseRun {
        outcome: if misses.is_empty() { Outcome::Passed } else { Outcome::Failed(misses) },
        ended: tested.run.outcome(),
        ticks: tested.run.ticks.len(),
        calls: tested.run.total_calls(),
        printout,
        expects: scenario.expect.is_some() || printed.is_some(),
        scenario: Some(scenario),
        timeline: timeline(&tested.run),
        fix,
        of,
    }
}

/// What a name typed for a scenario is as a file's: lower case, `_` for a
/// space, nothing a file name cannot hold.
fn file_word(name: &str) -> String {
    let word: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c == ' ' || c == '-' { '_' } else { c })
        .filter(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    word.trim_matches('_').to_owned()
}

impl RulesEditor {
    /// The script's scenarios, listed again when another script is open or
    /// it is saved elsewhere ([`Self::cases_read`] reads the folder now).
    pub fn cases_listed(&mut self) -> &[Case] {
        let now = (self.path.clone(), declared_name(&self.text));
        if self.cases.of.as_ref() != Some(&now) {
            self.cases_read();
        }
        &self.cases.list
    }

    /// Lists the scenarios again: the folder may have others.
    pub fn cases_read(&mut self) {
        let name = declared_name(&self.text);
        let mut list: Vec<Case> = self.path.as_deref().map(files_of).unwrap_or_default();
        for s in name.as_deref().map(builtin::scenarios).unwrap_or_default() {
            if !list.iter().any(|c| c.name == s.name) {
                list.push(Case { name: s.name.to_owned(), from: Origin::Builtin(s.json) });
            }
        }
        self.cases.runs.retain(|name, _| list.iter().any(|c| c.name == *name));
        self.cases.list = list;
        self.cases.of = Some((self.path.clone(), name));
    }

    /// Runs the scenario `name`, or every one of the script's. The number
    /// run and the number that passed.
    pub fn cases_run(&mut self, name: Option<&str>) -> Result<(usize, usize), String> {
        self.cases_read();
        let list: Vec<Case> = self.cases.list.iter().filter(|c| name.is_none_or(|n| c.name == n)).cloned().collect();
        match name {
            Some(name) if list.is_empty() => return Err(format!("the script has no scenario {name}")),
            None if list.is_empty() => return Err("the script has no scenarios yet".to_owned()),
            _ => {}
        }
        let mut passed = 0;
        for case in &list {
            let done = run(&self.text, case);
            passed += usize::from(done.passed());
            self.cases.runs.insert(case.name.clone(), done);
        }
        Ok((list.len(), passed))
    }

    /// Whether `run` is of the text as it is.
    pub fn case_is_now(&self, run: &CaseRun) -> bool {
        run.of == hash(&self.text)
    }

    /// Why no match can be kept, when none can.
    pub fn keep_refusal(&self) -> Option<&'static str> {
        if self.path.is_none() {
            return Some("Save the script first: its scenarios are kept beside its file");
        }
        match &self.analysis.check {
            Some(c) if !c.ok => Some("The script does not build"),
            _ => None,
        }
    }

    /// Plays the match of `seed` and keeps it beside the script as the
    /// scenario `name`, which expects from now on what the match came to.
    /// Answers its file, and what a scenario file could not hold.
    pub fn keep_match(&mut self, name: &str, seed: u64) -> Result<(PathBuf, Vec<String>), String> {
        if let Some(why) = self.keep_refusal() {
            return Err(why.to_owned());
        }
        let path = self.path.clone().ok_or("the script has no file")?;
        let (Some(dir), Some(own)) = (path.parent(), stem(&path)) else {
            return Err(format!("{} is no script's file", path.display()));
        };
        let word = match file_word(name) {
            w if w.is_empty() => format!("match_{seed}"),
            w => w,
        };
        let folder = dir.join(FOLDER);
        let file = folder.join(format!("{own}_{word}.json"));
        if file.fs_exists() {
            return Err(format!("{} is there already: give it another name", file.display()));
        }
        let setup = sim::Setup { seed, length: Some(KEPT_SECONDS), ..sim::Setup::default() };
        let played = sim::simulate(&self.text, &setup).map_err(|e| format!("the match did not play: {}", why(e)))?;
        let (mut scenario, left) = sim::to_file(&played.scenario);
        let tested = expect::test(&self.text, &scenario)?;
        if !tested.passed() {
            return Err(format!("the match is not worth keeping: {}", tested.run.outcome()));
        }
        scenario.expect = Some(Expect::of(&tested.run));
        let json = serde_json::to_string(&scenario).map_err(|e| e.to_string())?;
        fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        fs::write(&file, json + "\n").map_err(|e| format!("{}: {e}", file.display()))?;
        self.cases_read();
        let kept = format!("{own}_{word}");
        if self.cases.list.iter().any(|c| c.name == kept) {
            self.cases_run(Some(&kept))?;
        }
        Ok((file, left))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slayer_at(dir: &Path, name: &str) -> RulesEditor {
        let mut r = RulesEditor::default();
        r.open_starter("Slayer").unwrap();
        r.save(Some(&dir.join(name))).unwrap();
        r.refresh();
        r
    }

    #[test]
    fn a_builtin_has_its_own_scenarios_and_a_change_of_its_rules_fails_one_on_a_line() {
        let mut r = RulesEditor::default();
        r.open_starter("Capture the Flag").unwrap();
        let names: Vec<String> = r.cases_listed().iter().map(|c| c.name.clone()).collect();
        assert_eq!(names, ["ctf_capture", "ctf_flag_return"]);
        assert_eq!(r.cases_run(None).unwrap(), (2, 2));
        r.set_option("flag_points", 3).unwrap();
        assert!(!r.case_is_now(r.cases.run_of("ctf_capture").unwrap()), "the text changed since");
        assert_eq!(r.cases_run(None).unwrap(), (2, 1));
        let run = r.cases.run_of("ctf_capture").unwrap();
        assert!(r.case_is_now(run));
        let Outcome::Failed(misses) = &run.outcome else { panic!("{run:?}") };
        assert_eq!(misses[0].words, "player 0 scored 3, not 1");
        assert!(misses[0].line.is_some());
        assert_eq!(r.cases_run(Some("nope")).unwrap_err(), "the script has no scenario nope");
    }

    #[test]
    fn a_kept_match_is_the_scripts_and_passes_until_the_rules_change() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = slayer_at(dir.path(), "mine.rules");
        let (file, _) = r.keep_match("First go", 3).unwrap();
        assert_eq!(file, dir.path().join("scenarios/mine_first_go.json"));
        assert!(r.cases.run_of("mine_first_go").unwrap().passed());
        assert!(r.keep_match("first go", 4).unwrap_err().contains("is there already"));
        r.set_option("kill_points", 5).unwrap();
        r.cases_run(Some("mine_first_go")).unwrap();
        assert!(!r.cases.run_of("mine_first_go").unwrap().passed());
        // Another script's scenarios are not this one's.
        let mut other = slayer_at(dir.path(), "other.rules");
        assert!(other.cases_listed().iter().all(|c| matches!(c.from, Origin::Builtin(_))));
    }

    #[test]
    fn a_printout_kept_beside_a_scenario_is_what_it_expects() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = slayer_at(dir.path(), "mine.rules");
        let folder = dir.path().join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("mine_kill.json"), r#"{"players":[{"slot":0},{"slot":1,"team":1}],"ticks":[{}]}"#).unwrap();
        r.cases_run(Some("mine_kill")).unwrap();
        let run = r.cases.run_of("mine_kill").unwrap().clone();
        assert!(run.passed() && !run.expects);
        std::fs::write(folder.join("mine_kill.expected"), &run.printout).unwrap();
        r.cases_run(Some("mine_kill")).unwrap();
        assert!(r.cases.run_of("mine_kill").unwrap().passed() && r.cases.run_of("mine_kill").unwrap().expects);
        std::fs::write(folder.join("mine_kill.expected"), "tick 0: 9 calls\n").unwrap();
        r.cases_run(Some("mine_kill")).unwrap();
        assert!(matches!(&r.cases.run_of("mine_kill").unwrap().outcome, Outcome::Failed(m) if m[0].words.starts_with("output line 1 ")));
    }

    #[test]
    fn a_file_that_is_no_scenario_and_a_script_that_does_not_build_say_why() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = slayer_at(dir.path(), "mine.rules");
        std::fs::create_dir_all(dir.path().join(FOLDER)).unwrap();
        std::fs::write(dir.path().join("scenarios/mine_bad.json"), "{\"tick\":[]}").unwrap();
        r.cases_run(Some("mine_bad")).unwrap();
        assert!(matches!(&r.cases.run_of("mine_bad").unwrap().outcome, Outcome::Refused(why) if why.starts_with("it is no scenario")));
        r.set_text("rules".to_owned());
        r.refresh();
        assert_eq!(r.keep_refusal(), Some("The script does not build"));
    }

    #[test]
    fn an_unsaved_script_keeps_no_match() {
        let mut r = RulesEditor::default();
        assert!(r.keep_match("x", 1).unwrap_err().starts_with("Save the script first"));
    }
}
