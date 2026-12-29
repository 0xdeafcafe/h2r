//! The picker's read model and the lifetime of a Resume choice. A new
//! launch can precede a retail save by an entire mission. Until the save
//! succeeds the previous retail checkpoint is still authoritative.
use super::{Gm, RETAIL_CAMPAIGN, State};
use crate::layout_glue::ReadGm;
use crate::{sandbox, skulls, skulls_custom};
use guest_layout::GuestMemory;
use std::collections::BTreeMap;
use vfs::level_map::Mix;

/// Manifest keys can contain only lower-case letters, digits and underscores.
pub(crate) const RETAIL_KEY: &str = "@retail";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct SavedRun {
    pub map: u32,
    pub level: String,
    pub difficulty: Option<u16>,
    pub checkpoint: bool,
    /// Stable setting keys. Some(empty) is an explicitly skull-free run.
    pub skulls: Option<Vec<String>>,
    /// Campaign mix only, including the gameplay and AI characters axes.
    pub sandbox: Option<String>,
}

#[derive(Default)]
pub(crate) struct RunSettings {
    pub skulls: Option<Vec<String>>,
    pub sandbox: Option<String>,
}

impl RunSettings {
    pub fn capture(m: &dyn GuestMemory) -> Self {
        let skulls = skulls::flags(&ReadGm(m)).map(|flags| {
            let custom = skulls_custom::campaign();
            skulls::SKULLS
                .iter()
                .enumerate()
                .filter(|(i, _)| flags.get(*i).copied().unwrap_or_else(|| custom.has(*i)))
                .map(|(_, d)| d.key.to_owned())
                .collect()
        });
        let sandbox = Mix::parse(&sandbox::get())
            .ok()
            .map(|m| m.for_campaign().id());
        Self { skulls, sandbox }
    }
}

impl State {
    /// A read-only copy of the retail profile fields. Re-read on every
    /// picker visit, even when this player has no Resume.
    pub fn retail_finished(&self, profile: &str) -> Option<[i64; 4]> {
        self.selection.runs().finished.get(profile).copied()
    }

    pub fn retail_info(&self) -> crate::campaign_info::RetailInfo {
        let runs = self.selection.runs();
        crate::campaign_info::RetailInfo::new(
            runs.missions.clone(),
            runs.finished.values().copied(),
        )
    }

    pub(crate) fn refresh_saves(&self, m: &dyn GuestMemory) {
        use super::{block, cl, element0, elements, legacy_checkpoint};
        use skulls::{LOCAL_PLAYERS, SLOT_STRIDE, SLOTS};
        let gm = ReadGm(m);
        let missions: Vec<_> = gm
            .u32(super::GLOBALS_TAG)
            .and_then(|matg| element0(&gm, matg, super::MATG_UI))
            .and_then(|ui| block(&gm, ui + super::UI_LEVELS, super::UI_LEVEL_LEN as u32))
            .and_then(|b| elements(&gm, &b))
            .unwrap_or_default()
            .iter()
            .filter_map(|r| cl::read_ui_level(r))
            .filter(|(game, map, _, _)| *game == RETAIL_CAMPAIGN && *map != cl::FREE)
            .map(|(_, map, _, name)| (map, name))
            .collect();
        let finished = (0..LOCAL_PLAYERS)
            .filter_map(|slot| {
                let profile = skulls::slot_name(&gm, slot)?;
                // 0x19043f stores the highest completed map per difficulty in
                // the slot's profile at +0xec. -1 means no mission finished.
                let base = SLOTS + slot * SLOT_STRIDE + 0x18 + 0xec;
                let mut ids = [-1; 4];
                for (i, id) in ids.iter_mut().enumerate() {
                    *id = i64::from(gm.u32(base + 4 * i as u32)? as i32);
                }
                Some((profile, ids))
            })
            .collect();
        let retail = if legacy_checkpoint::has_checkpoint(m) && !legacy_checkpoint::recover(self, m)
        {
            legacy_checkpoint::retail_run(self, m, &missions)
        } else {
            None
        };
        let mut runs = self.selection.runs();
        runs.clear();
        runs.launch = None;
        runs.retail = retail;
        runs.finished = finished;
        runs.missions = missions;
    }

    /// Halo 2's own saved run for `profile`, for a preview: the game reads
    /// it from its checkpoint.
    pub(crate) fn set_retail_run(&self, profile: &str, run: SavedRun) {
        self.selection.runs().retail = Some((profile.into(), run));
    }

    /// One player's Resume, independent of the currently highlighted row.
    /// Do not merge saves across profiles as we do for level unlocks.
    pub fn saved_run(&self, profile: &str, campaign: u32) -> Option<SavedRun> {
        if campaign == RETAIL_CAMPAIGN {
            let runs = self.selection.runs();
            let (owner, run) = runs.retail.as_ref()?;
            return (owner == profile).then(|| run.clone());
        }
        let game = self.built.iter().find(|g| g.campaign_id == campaign)?;
        let p = self.progress.get(profile, &game.key)?;
        let (level, same) = p.resumed(game)?;
        Some(SavedRun {
            map: level.map_id,
            level: level.names[0].clone(),
            difficulty: p.difficulty.filter(|&d| d <= 3),
            checkpoint: p.checkpoint && same,
            skulls: p.skulls,
            sandbox: p.sandbox,
        })
    }
}

#[derive(Debug, Default)]
pub(crate) struct Runs {
    missions: Vec<(u32, String)>,
    finished: BTreeMap<String, [i64; 4]>,
    retail: Option<(String, SavedRun)>,
    pub launch: Option<(String, u32, u16)>,
    pub reading: Option<(String, u32)>,
    resume: Option<(String, u32, SavedRun)>,
    sandbox: Option<(String, String)>,
}

impl Runs {
    /// Do this before the scenario preload. Only the active VFS mix changes.
    /// Settings (including all multiplayer choices) stay untouched.
    pub fn begin(&mut self, profile: String, campaign: u32, run: SavedRun) {
        self.clear();
        if let Some(id) = &run.sandbox {
            let mix = Mix::parse(id).map(|m| m.for_campaign());
            match mix {
                Ok(m) if m.axes().iter().all(|(_, id)| sandbox::offers(id)) => {
                    let current = sandbox::get();
                    let saved = m.id();
                    if current != saved {
                        sandbox::set(&saved);
                        self.sandbox = Some((current, saved));
                    }
                }
                _ => {
                    logging::warn!(target: "campaigns", "saved campaign sandbox {id:?} unavailable")
                }
            }
        }
        self.resume = Some((profile, campaign, run));
    }

    pub fn clear(&mut self) {
        self.resume = None;
        self.reading = None;
        if let Some((previous, applied)) = self.sandbox.take()
            && sandbox::get() == applied
        {
            // A settings edit during play takes precedence.
            sandbox::set(&previous);
        }
    }

    pub fn matching(
        &self,
        profiles: &[String],
        game: u32,
        map: u32,
        difficulty: u16,
    ) -> Option<&SavedRun> {
        let (owner, campaign, run) = self.resume.as_ref()?;
        (profiles == std::slice::from_ref(owner)
            && game == *campaign
            && map == run.map
            && run.difficulty.is_none_or(|d| d == difficulty))
        .then_some(run)
    }
}

#[cfg(test)]
mod tests {
    use crate::campaigns::Progress;

    #[test]
    fn partial_installs_resolve_clears_by_basename_and_preserve_missing_missions() {
        let mut games = crate::campaign_menu::tests::state().built;
        let root = std::env::temp_dir().join(format!("h2-clears-{}", std::process::id()));
        let path = root.join("progress.toml");
        let key = games[0].key.clone();
        let mut progress = Progress::load(path.clone()).0;
        progress.index_levels(&games);
        let first = games[0].levels[0].map_id;
        let second = games[0].levels[1].map_id;
        assert!(progress.finished("Chief", &key, 2, second));
        assert!(!progress.finished("Chief", &key, 2, first));
        // The first mission now occupies the missing second mission’s id.
        let removed = games[0].levels.remove(1);
        games[0].levels[0].map_id = second;
        let mut partial = Progress::load(path.clone()).0;
        partial.index_levels(&games);
        assert_eq!(partial.get("Chief", &key).unwrap().finished[2], -1);
        assert_eq!(partial.max(&["Chief".into()], &key), -1);
        assert!(partial.finished("Chief", &key, 2, second));
        games[0].levels[0].map_id = first;
        games[0].levels.insert(1, removed);
        let mut restored = Progress::load(path).0;
        restored.index_levels(&games);
        assert_eq!(
            restored.get("Chief", &key).unwrap().finished[2],
            i64::from(second)
        );
        assert_eq!(restored.max(&["Chief".into()], &key), second as i32);
        std::fs::remove_dir_all(root).unwrap();
    }
}
