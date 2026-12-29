//! Detail for the focused campaign and saved run in the campaign picker
//! (docs/games/h1-runtime/campaign-picker.md "The picker's detail pane").
//! [`Info`] uses the campaign lists, profile progress and settings.
//! [`Info::text`] puts mission and collection details before story and facts.

use content::campaign_list::Built;
use vfs::level_map::Mix;

use crate::campaigns::{CampaignProgress, Progress, RETAIL_CAMPAIGN, SavedRun};
use crate::ui_kit::text::join_sentences;

/// Halo 2's own line for the pane (it has no manifest).
pub const HALO2_DESCRIPTION: &str = "The war comes home to Earth, and a second ring waits.";

/// The difficulties, easy to legendary, as the profile's progress counts
/// them (`campaigns::CampaignProgress::finished`).
pub const DIFFICULTIES: [&str; 4] = ["Easy", "Normal", "Heroic", "Legendary"];

/// Release year and studio for the known campaign keys. Halo 2 has no key.
pub fn facts(key: Option<&str>) -> Option<(u16, &'static str)> {
    match key {
        None => Some((2004, "Bungie")),
        Some("halo1") => Some((2001, "Bungie")),
        Some("halo3") => Some((2007, "Bungie")),
        Some(_) => None,
    }
}

/// The level select's extent and the completions recorded by the profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reached {
    pub reached: usize,
    pub total: usize,
    /// Hardest clear of the last mission, as an index into [`DIFFICULTIES`].
    pub beaten: Option<usize>,
    /// Index of the furthest recorded clear in campaign order.
    pub furthest_completed: Option<usize>,
    /// Hardest recorded clear of any mission, as an index into [`DIFFICULTIES`].
    pub highest_difficulty_completed: Option<usize>,
}

/// Map IDs are in play order. Each difficulty records the highest cleared
/// map ID, or -1. Following the original constructor at 0x2c4ea0, full
/// details extend through the first mission above that progress. A
/// completion requires a matching map ID.
pub fn reached(map_ids: &[u32], finished: [i64; 4]) -> Reached {
    let best = finished.iter().copied().max().unwrap_or(-1);
    let done = map_ids.iter().filter(|&&id| i64::from(id) <= best).count();
    let mut furthest_completed = None;
    let mut highest_difficulty_completed = None;
    let mut beaten = None;
    for (difficulty, id) in finished.into_iter().enumerate() {
        if let Some(mission) = map_ids.iter().position(|&map| i64::from(map) == id) {
            furthest_completed = furthest_completed.max(Some(mission));
            highest_difficulty_completed = Some(difficulty);
            if mission + 1 == map_ids.len() {
                beaten = Some(difficulty);
            }
        }
    }
    Reached {
        reached: (done + 1).min(map_ids.len()),
        total: map_ids.len(),
        beaten,
        furthest_completed,
        highest_difficulty_completed,
    }
}

/// Halo 2 data read when the picker opens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RetailInfo {
    /// Retail campaign entries from the level-select globals, as (map ID, title).
    pub missions: Vec<(u32, String)>,
    /// The greatest finished map ID per difficulty over the local profiles.
    /// `None` means unavailable. A readable profile with no clears uses `-1`.
    pub finished: Option<[i64; 4]>,
}

impl RetailInfo {
    /// Merge the readable local profile records for these retail missions.
    pub fn new(missions: Vec<(u32, String)>, profiles: impl IntoIterator<Item = [i64; 4]>) -> Self {
        let finished = merge_finished(profiles, |id| {
            id != content::campaign_list::FREE && missions.iter().any(|&(map, _)| map == id)
        });
        Self { missions, finished }
    }
}

fn merge_finished(
    profiles: impl IntoIterator<Item = [i64; 4]>,
    is_mission: impl Fn(u32) -> bool,
) -> Option<[i64; 4]> {
    let mut finished = [-1i64; 4];
    let mut has_profile = false;
    let mut has_finished_map = false;
    for profile in profiles {
        has_profile = true;
        for (best, id) in finished.iter_mut().zip(profile) {
            has_finished_map |= id > 0;
            if u32::try_from(id).is_ok_and(&is_mission) {
                *best = (*best).max(id);
            }
        }
    }
    // A saved map absent from this list cannot prove a clear here or
    // establish that the player has never finished a mission.
    (has_profile && (!has_finished_map || finished != [-1; 4])).then_some(finished)
}

/// Everything the pane says about one campaign.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub name: String,
    pub description: String,
    pub facts: Option<(u16, &'static str)>,
    /// Its mission count, when the mission list is available.
    pub levels: Option<usize>,
    pub progress: Option<Reached>,
    /// Display name of the furthest mission with a recorded clear.
    pub furthest_completed: Option<String>,
    /// Distinct collected skulls, when this campaign has a pickup store.
    pub skulls_found: Option<usize>,
}

impl Info {
    /// Halo 2's card before the picker has read its mission data.
    pub fn halo2() -> Self {
        Info {
            name: "Halo 2".into(),
            description: HALO2_DESCRIPTION.into(),
            facts: facts(None),
            ..Self::default()
        }
    }

    /// Halo 2's card from the same records as level select and profile progress.
    pub fn halo2_with_data(retail: Option<&RetailInfo>, skulls_found: Option<usize>) -> Self {
        let mut info = Self::halo2();
        info.skulls_found = skulls_found;
        let Some(retail) = retail else {
            return info;
        };
        let mut missions: Vec<_> = retail
            .missions
            .iter()
            .filter(|(id, _)| *id != content::campaign_list::FREE)
            .map(|(id, title)| (*id, title.as_str()))
            .collect();
        // The retail level-select array sorts by map ID.
        missions.sort_by_key(|&(id, _)| id);
        missions.dedup_by_key(|mission| mission.0);
        if missions.is_empty() {
            return info;
        }
        info.with_missions(&missions, retail.finished)
    }

    /// An installed campaign with per-profile progress in its current map IDs.
    pub fn ours(b: &Built, progress: &[CampaignProgress]) -> Self {
        // A film level has no progress and is no mission.
        let played = b.missions();
        let missions: Vec<_> = played
            .iter()
            .map(|level| (level.map_id, level.names[0].as_str()))
            .collect();
        // With no entry in the progress file, this campaign has no recorded clear.
        let finished = merge_finished(progress.iter().map(|p| p.finished).chain([[-1; 4]]), |id| {
            played.iter().any(|level| level.map_id == id)
        });
        Info {
            name: b.names[0].clone(),
            description: match b.levels.as_slice() {
                [level] if b.descriptions[0].trim().is_empty() => level.names[0].clone(),
                _ => b.descriptions[0].clone(),
            },
            facts: facts(Some(&b.key)),
            ..Self::default()
        }
        .with_missions(&missions, finished)
    }

    fn with_missions(mut self, missions: &[(u32, &str)], finished: Option<[i64; 4]>) -> Self {
        self.levels = Some(missions.len());
        let ids: Vec<_> = missions.iter().map(|&(id, _)| id).collect();
        let Some(finished) = merge_finished(finished, |id| ids.contains(&id)) else {
            return self;
        };
        let progress = reached(&ids, finished);
        self.furthest_completed = progress
            .furthest_completed
            .map(|i| missions[i].1.to_owned());
        self.progress = Some(progress);
        self
    }

    /// The pane's text, wrapped by the guest widget.
    pub fn text(&self) -> String {
        let mut sentences = Vec::new();
        if let Some(n) = self.levels {
            let unit = if n == 1 { "mission" } else { "missions" };
            sentences.push(format!("{n} {unit}"));
        }
        if let Some(progress) = self.progress {
            if let Some(level) = &self.furthest_completed {
                sentences.push(format!("Furthest clear is {level}"));
            }
            match progress.highest_difficulty_completed {
                Some(d) => sentences.push(format!("Highest clear on {}", DIFFICULTIES[d])),
                None => sentences.push("No missions completed".into()),
            }
        }
        if let Some(n) = self.skulls_found {
            let unit = if n == 1 { "skull" } else { "skulls" };
            sentences.push(format!("{n} {unit} found"));
        }
        if let Some((year, studio)) = self.facts {
            sentences.push(format!("{year}, {studio}"));
        }
        sentences.push(self.description.clone());
        join_sentences(sentences)
    }
}

/// The picker's rows before its retail data or settings are available.
pub fn infos(
    built: &[Built],
    rows: &[(u32, String)],
    progress: &Progress,
    profiles: &[String],
) -> Vec<Info> {
    infos_with_data(built, rows, progress, profiles, None, None)
}

/// The picker cards in row order, with separate progress for each campaign.
/// `store` supplies Halo 2's collected skulls for these local profiles.
pub fn infos_with_data(
    built: &[Built],
    rows: &[(u32, String)],
    progress: &Progress,
    profiles: &[String],
    retail: Option<&RetailInfo>,
    store: Option<&settings::Store>,
) -> Vec<Info> {
    rows.iter()
        .map(|(id, name)| {
            if *id == RETAIL_CAMPAIGN {
                let skulls = store
                    .filter(|_| !profiles.is_empty())
                    .map(|store| collected_skulls(store, profiles));
                return Info::halo2_with_data(retail, skulls);
            }
            match built.iter().find(|b| b.campaign_id == *id) {
                Some(b) => {
                    let p: Vec<CampaignProgress> = profiles
                        .iter()
                        .filter_map(|n| progress.get(n, &b.key))
                        .collect();
                    Info::ours(b, &p)
                }
                None => Info {
                    name: name.clone(),
                    ..Info::default()
                },
            }
        })
        .collect()
}

fn collected_skulls(store: &settings::Store, profiles: &[String]) -> usize {
    let mut found = [false; crate::skulls::TOTAL];
    for profile in profiles {
        for (index, _) in crate::skulls::collected(store, profile) {
            found[index] = true;
        }
    }
    found.into_iter().filter(|&seen| seen).count()
}

/// Compact detail for a focused saved run. Older saves can omit difficulty,
/// skulls and sandbox, so the corresponding detail is conditional.
pub fn resume_detail(run: &SavedRun) -> String {
    let mut parts = vec![match run
        .difficulty
        .and_then(|d| DIFFICULTIES.get(usize::from(d)))
    {
        Some(difficulty) => format!("{} ({difficulty})", run.level),
        None => run.level.clone(),
    }];
    parts.push(if run.checkpoint {
        "Saved checkpoint".into()
    } else {
        "Restarts mission".into()
    });
    if let Some(skulls) = &run.skulls {
        parts.push(match skulls.len() {
            0 => "No skulls enabled".into(),
            1 => "1 skull enabled".into(),
            n => format!("{n} skulls enabled"),
        });
    }
    for (label, choice) in saved_selections(run) {
        parts.push(format!("{label} ({choice})"));
    }
    join_sentences(parts)
}

fn sandbox_name(id: &str) -> &str {
    match id {
        vfs::level_map::NATIVE => "Native",
        "halo1" => "Halo 1",
        "halo2" => "Halo 2",
        "halo3" => "Halo 3",
        _ => id,
    }
}

/// The same resolved choices on Review Mission and Resume. The preset
/// can differ from every choice, so compare the effective values.
pub(crate) fn selections(mix: &Mix) -> Vec<(&'static str, String)> {
    // Keep the order and wording from the two Sandbox pages.
    let axes = [&mix.gameplay, &mix.physics, &mix.hud, &mix.weapons, &mix.vehicles, &mix.bipeds, &mix.characters];
    let choices = crate::h1_options::CAMPAIGN[1..].iter()
        .zip(axes)
        .map(|(row, value)| (row.label, value));
    if axes.iter().all(|id| *id == &mix.hud) {
        return vec![(crate::skulls_menu::SANDBOX, sandbox_name(&mix.hud).into())];
    }
    choices
        .map(|(label, id)| (label, if label == "Physics" && id == "native" { "The level's own".into() } else { sandbox_name(id).into() }))
        .collect()
}

/// A legacy save with no recorded choices makes no claim about the
/// sandbox. The current profile's next launch can have different settings.
pub(crate) fn saved_selections(run: &SavedRun) -> Vec<(&'static str, String)> {
    run.sandbox
        .as_deref()
        .and_then(|id| Mix::parse(id).ok())
        .map(|mix| selections(&mix.for_campaign()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::campaign_list::{self as cl, CampaignManifest, FIXTURE, HALO1};

    fn built() -> Vec<Built> {
        let ms = [
            CampaignManifest::parse(HALO1).unwrap(),
            CampaignManifest::parse(FIXTURE).unwrap(),
        ];
        cl::build(&ms, &[1], &[0x65]).unwrap()
    }

    #[test]
    fn films_are_not_counted_as_missions() {
        let ms = [CampaignManifest::parse(cl::HALO3).unwrap()];
        let b = cl::build(&ms, &[1], &[0x65]).unwrap().remove(0);
        assert_eq!(b.levels.len(), 11);
        assert_eq!(Info::ours(&b, &[]).levels, Some(9));
        // The last mission beats the campaign, though Epilogue follows it.
        let done = CampaignProgress {
            finished: [-1, i64::from(b.levels[9].map_id), -1, -1],
            ..CampaignProgress::default()
        };
        let info = Info::ours(&b, &[done]);
        assert_eq!(info.progress.unwrap().beaten, Some(1));
        assert_eq!(info.furthest_completed.as_deref(), Some("Halo"));
    }

    /// The level select's rule, per campaign: finished levels and the next
    /// one; beaten on the hardest difficulty the last level fell on.
    #[test]
    fn progress_counts_the_levels_the_level_select_lists() {
        let ids = [0x1001, 0x1002, 0x1003];
        for (finished, want) in [
            ([-1, -1, -1, -1], (1, None)),
            ([0x1001, -1, -1, -1], (2, None)),
            ([-1, -1, 0x1002, -1], (3, None)),
            ([0x1003, -1, -1, -1], (3, Some(0))),
            ([0x1003, 0x1003, 0x1003, 0x1001], (3, Some(2))),
            ([-1, -1, -1, 0x1003], (3, Some(3))),
        ] {
            let r = reached(&ids, finished);
            assert_eq!((r.reached, r.beaten), want, "{finished:x?}");
            assert_eq!(r.total, 3);
        }
    }

    #[test]
    fn the_pane_says_the_line_the_facts_and_the_progress() {
        let b = built();
        let fresh = Info::ours(&b[0], &[]);
        assert_eq!(
            fresh.text(),
            "10 missions. No missions completed. 2001, Bungie. \
             An ancient ring, and the secret it was built to keep."
        );
        // The earlier Legendary clear and the later Heroic clear both matter.
        let a = CampaignProgress {
            finished: [-1, -1, -1, 0x1004],
            last: 0x1005,
            ..Default::default()
        };
        let c = CampaignProgress {
            finished: [-1, -1, 0x100a, -1],
            last: 0x100a,
            ..Default::default()
        };
        let both = Info::ours(&b[0], &[a, c]);
        assert_eq!(both.progress.unwrap().reached, 10);
        assert_eq!(
            both.text(),
            "10 missions. Furthest clear is The Maw. Highest clear on Legendary. \
             2001, Bungie. An ancient ring, and the secret it was built to keep."
        );
        // The test campaign has no facts.
        let t = Info::ours(&b[1], &[]);
        assert_eq!(t.facts, None);
        assert_eq!(
            t.text(),
            "3 missions. No missions completed. Retail Halo 2 levels, listed as a second campaign."
        );
        let single = Info {
            levels: Some(1),
            progress: None,
            ..t
        };
        assert_eq!(
            single.text(),
            "1 mission. Retail Halo 2 levels, listed as a second campaign."
        );
        // Halo 2: its line and facts; its progress is the profile's.
        assert_eq!(
            Info::halo2().text(),
            "2004, Bungie. The war comes home to Earth, and a second ring waits."
        );
    }

    #[test]
    fn a_launch_or_unmatched_map_is_not_a_completed_mission() {
        let b = built();
        let launch = CampaignProgress {
            finished: [-1; 4],
            last: 0x1004,
            difficulty: Some(3),
            checkpoint: true,
            ..Default::default()
        };
        let info = Info::ours(&b[0], &[launch]);
        assert!(info.text().contains("No missions completed"));
        assert_eq!(info.furthest_completed, None);

        let stale = CampaignProgress {
            finished: [-1, -1, -1, 0x200a],
            ..Default::default()
        };
        let info = Info::ours(&b[0], &[stale]);
        assert_eq!(info.progress, None);
        assert_eq!(info.furthest_completed, None);
    }

    #[test]
    fn infos_follow_the_picker_s_rows_and_the_signed_in_profiles() {
        let b = built();
        let picker = crate::campaigns::Picker::new(&b);
        let progress = Progress::memory();
        progress.finished("Chief", "halo1", 1, 0x1002);
        progress.finished("Arbiter", "halo1", 3, 0x1004);
        let infos = infos(&b, &picker.rows, &progress, &["Chief".into()]);
        let names: Vec<&str> = infos.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(
            names,
            ["Halo: Combat Evolved", "Halo 2", "Second Campaign (test)"]
        );
        assert_eq!(infos[0].progress.unwrap().reached, 3, "Chief's alone");
        assert_eq!(infos[1], Info::halo2());
        let two = super::infos(
            &b,
            &picker.rows,
            &progress,
            &["Chief".into(), "Arbiter".into()],
        );
        assert_eq!(two[0].progress.unwrap().reached, 5);
    }

    #[test]
    fn retail_data_and_collected_skulls_stay_on_the_halo2_card() {
        let b = built();
        let picker = crate::campaigns::Picker::new(&b);
        let progress = Progress::memory();
        progress.finished("Chief", "halo1", 1, 0x1002);
        progress.finished("Chief", &b[1].key, 0, b[1].levels[0].map_id);
        let defs: Vec<_> = crate::skulls::SKULLS.iter().collect();
        let store = settings::Store::defaults(&defs);
        for (profile, i, enabled) in [
            ("Chief", 0, false),
            ("Arbiter", 0, true),
            ("Arbiter", crate::skulls::COUNT, false),
            ("Guest", 1, true),
        ] {
            store
                .profile_set(profile, defs[i].key, settings::Value::Bool(enabled))
                .unwrap();
        }
        let retail = RetailInfo::new(
            vec![
                (105, "Outskirts".into()),
                (104, "Cairo Station".into()),
                (105, "Outskirts".into()),
                (cl::FREE, String::new()),
            ],
            [[-1, 105, -1, -1], [-1, -1, -1, 104], [-1, 0x100a, -1, -1]],
        );
        let infos = infos_with_data(
            &b,
            &picker.rows,
            &progress,
            &["Chief".into(), "Arbiter".into()],
            Some(&retail),
            Some(&store),
        );
        assert_eq!(infos[0].furthest_completed.as_deref(), Some("Halo"));
        assert_eq!(infos[0].skulls_found, None);
        assert_eq!(
            infos[1].text(),
            "2 missions. Furthest clear is Outskirts. Highest clear on Legendary. 2 skulls found. \
             2004, Bungie. The war comes home to Earth, and a second ring waits."
        );
        assert_eq!(
            infos[2].furthest_completed.as_deref(),
            Some("Outskirts (2)")
        );
        assert_eq!(infos[2].skulls_found, None);
    }

    #[test]
    fn missing_retail_profile_data_is_distinct_from_a_fresh_profile() {
        let missions = vec![(104, "Cairo Station".into())];
        let unknown = Info::halo2_with_data(Some(&RetailInfo::new(missions.clone(), [])), None);
        assert_eq!(unknown.levels, Some(1));
        assert_eq!(unknown.progress, None);
        assert_eq!(unknown.skulls_found, None);
        let fresh = Info::halo2_with_data(Some(&RetailInfo::new(missions, [[-1; 4]])), Some(0));
        assert!(
            fresh
                .text()
                .starts_with("1 mission. No missions completed. 0 skulls found.")
        );
    }

    #[test]
    fn resume_detail_uses_recorded_setup_and_checkpoint() {
        let mut mix = vfs::level_map::Mix::uniform("halo2");
        mix.gameplay = "halo1".into();
        mix.characters = "native".into();
        let run = SavedRun {
            map: 0x1004,
            level: "The Silent Cartographer".into(),
            difficulty: Some(3),
            checkpoint: true,
            skulls: Some(vec!["skulls.blind".into()]),
            sandbox: Some(mix.for_campaign().id()),
        };
        assert_eq!(
            resume_detail(&run),
            "The Silent Cartographer (Legendary). Saved checkpoint. 1 skull enabled. \
             Gameplay (Halo 1). Physics (Halo 2). HUD (Halo 2). Weapons (Halo 2). Vehicles (Halo 2). \
             Player (Halo 2). AI Characters (Native)."
        );

        let legacy = SavedRun {
            difficulty: None,
            checkpoint: false,
            skulls: None,
            sandbox: None,
            ..run
        };
        assert_eq!(
            resume_detail(&legacy),
            "The Silent Cartographer. Restarts mission."
        );
        let empty_skulls = SavedRun {
            skulls: Some(vec![]),
            ..legacy
        };
        assert!(resume_detail(&empty_skulls).ends_with("No skulls enabled."));
    }
}
