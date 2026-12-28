//! The clankers that were saved: a folder each under this machine's
//! `models`, `clanker-<name>`, with what it is (`clanker.json`), the same
//! numbers as a tuning file `h2 sim` reads (`clanker.toml`) and a page for
//! whoever finds the folder (`README.md`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sim_bench::clanker::{MOVES, Player, REWARDS, Setup, Step};
use sim_bench::config::BotParams;

use super::{Open, fresh, round_id, slug, write};

pub const FORMAT: &str = "h2-clanker/1";
/// What the folders of clankers start with: other models lie beside them.
const PREFIX: &str = "clanker-";
const FILE: &str = "clanker.json";

/// A saved clanker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub format: String,
    /// Its folder's name.
    #[serde(skip)]
    pub id: String,
    pub name: String,
    /// Seconds since 1970.
    pub made: u64,
    pub skill: String,
    pub params: BotParams,
    /// The run and the step it is of.
    pub run: String,
    pub step: u32,
    /// What it was trained for.
    pub setup: Setup,
    /// What the step it began came to, and how far either way that may be off.
    pub reward: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<f64>,
    pub win: f64,
}

impl Model {
    pub fn check_name(name: &str) -> Result<(), String> {
        if name.trim().is_empty() || name.trim().chars().count() > 40 {
            return Err("Use a name of 1 to 40 characters".into());
        }
        Ok(())
    }

    /// The clanker `step` left.
    pub fn of(open: &Open, step: &Step, name: &str, made: u64) -> Result<Model, String> {
        let name = name.trim();
        Self::check_name(name)?;
        // The next step measured what this one left; until then its own start
        // is the nearest thing known.
        let measured = open.run.steps.iter().find(|s| s.n == step.n + 1).map_or(&step.start, |s| &s.start);
        Ok(Model {
            format: FORMAT.into(),
            id: String::new(),
            name: name.into(),
            made,
            skill: open.run.setup.learner.skill.clone(),
            params: step.params.clone(),
            run: open.id.clone(),
            step: step.n,
            setup: open.run.setup.clone(),
            reward: measured.reward,
            within: measured.within,
            win: measured.win,
        })
    }

    pub fn player(&self) -> Player {
        Player { name: self.name.clone(), model: Some(self.id.clone()), skill: self.skill.clone(), params: self.params.clone() }
    }

    /// Write it to a folder of its own under `dir`: the folder's name.
    pub fn save(&self, dir: &Path) -> Result<String, String> {
        let folder = fresh(dir, &format!("{PREFIX}{}", slug(&self.name)));
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        write(&folder.join("clanker.toml"), &sim_bench::tune::params_toml(&self.player().tuning())?)?;
        write(&folder.join("README.md"), &self.page())?;
        // Last: a folder without it is no clanker.
        write(&folder.join(FILE), &serde_json::to_string_pretty(self).map_err(|e| e.to_string())?)?;
        Ok(round_id(&folder))
    }

    /// Unlist only the bot written by this edit. Keep its folder intact,
    /// including any other files the owner has added.
    pub(super) fn unkeep(&self, dir: &Path) -> Result<(), String> {
        let path = dir.join(&self.id);
        if Self::read(&path).as_ref() != Some(self) {
            return Err("The kept bot changed on disk".into());
        }
        let target = fresh(dir, &format!(".undone-{}", self.id));
        std::fs::rename(path, target).map_err(|_| "Could not move the saved bot out of the list".to_owned())
    }

    fn read(folder: &Path) -> Option<Model> {
        let text = std::fs::read_to_string(folder.join(FILE)).ok()?;
        let model: Model = serde_json::from_str(&text).ok().filter(|m: &Model| m.format == FORMAT)?;
        model.params.problems("clanker").is_empty().then(|| Model { id: round_id(folder), ..model })
    }

    fn page(&self) -> String {
        let s = &self.setup;
        let rival = if s.itself { "itself" } else { &s.rival.name };
        let mut out = format!("# {}\n\nA Halo 2 clanker trained in Studio. It plays by the numbers below over the game's {} bot.\n\n", self.name, self.skill);
        let _ = writeln!(out, "- Trained on {} in {}, {} a side, against {rival}.", s.maps.join(", "), s.game_type, s.bots);
        let _ = writeln!(out, "- Step {} of run `{}`. It won {:.0} rounds in 100.", self.step, self.run, self.win * 100.0);
        let paid: Vec<String> = REWARDS.iter().filter(|r| s.weight(r.key) != 0.0).map(|r| format!("{} {}", r.name, s.weight(r.key))).collect();
        let _ = writeln!(out, "- Rewarded for: {}.\n\n| Number | Value |\n|---|---|", paid.join(", "));
        for m in MOVES {
            if let Some(v) = sim_bench::tune::get(&self.params, m.key) {
                let _ = writeln!(out, "| {} | {v:.3} |", m.name);
            }
        }
        out.push_str("\nPlay it in a sim match with `params = \"clanker.toml\"` on a `[[bot]]` (docs/live/sim-bench/sim.md).\n");
        out
    }
}

/// The clankers under `dir`, the newest first.
pub fn list(dir: &Path) -> Vec<Model> {
    let clanker = |p: &PathBuf| round_id(p).starts_with(PREFIX);
    let folders = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(clanker);
    let mut all: Vec<Model> = folders.filter_map(|p| Model::read(&p)).collect();
    all.sort_by(|a, b| b.made.cmp(&a.made).then_with(|| a.id.cmp(&b.id)));
    all
}
