//! Campaigns saved in a package (docs/apps/studio/game-campaigns.md): a
//! `data` item `campaigns/<key>/campaign.toml`, listed with the imported
//! ones. One that cannot be listed is refused by name, in the picker and in
//! the log, and takes no other campaign with it.
use std::path::Path;

use content::campaign_list::{self as cl, CampaignManifest};
use content::package::local::{self, DataFile};

use super::{Installed, StoreCampaigns, keep_playable, level_store};

/// The folder of a package its campaigns are in.
const DIR: &str = "campaigns/";

/// The key a package's file is a campaign of.
fn key_of(source: &str) -> Option<&str> {
    let key = source.strip_prefix(DIR)?.strip_suffix(cl::MANIFEST_FILE)?.strip_suffix('/')?;
    (!key.is_empty() && !key.contains('/')).then_some(key)
}

fn is_source(source: &str) -> bool {
    key_of(source).is_some()
}

/// Whether any package that is on carries a campaign, good or not.
pub fn any(data_root: &Path) -> bool {
    !local::data_files(data_root, &is_source).files.is_empty()
}

/// Adds the packages' campaigns to `out`, after those it holds.
pub(super) fn add(data_root: &Path, stored: &StoreCampaigns, disc_has: &dyn Fn(&str) -> bool, out: &mut Installed) {
    let read = local::data_files(data_root, &is_source);
    out.lines.extend(read.problems.into_iter().map(|p| format!("campaigns: {p}")));
    for file in &read.files {
        match one(file, stored, disc_has, &out.campaigns) {
            Ok((m, missing)) => {
                if !missing.is_empty() {
                    out.lines.push(format!(
                        "campaigns: {} ({}): no map for {}; listing the rest",
                        m.campaign.name,
                        file.name(),
                        missing.join(", ")
                    ));
                }
                out.campaigns.push(m);
            }
            Err((name, why)) => out.refuse(name, format!("{why} (package {})", file.title)),
        }
    }
}

/// The campaign in `file` with the missions this machine can play, and the
/// maps of those it cannot; else its name and why it is refused.
fn one(
    file: &DataFile,
    stored: &StoreCampaigns,
    disc_has: &dyn Fn(&str) -> bool,
    taken: &[CampaignManifest],
) -> Result<(CampaignManifest, Vec<String>), (String, String)> {
    let folder = key_of(&file.source).unwrap_or(&file.source);
    let text = file.text.as_ref().map_err(|e| (folder.to_owned(), format!("the file does not read: {e}")))?;
    let mut m = CampaignManifest::parse(text).map_err(|e| (folder.to_owned(), local::plain(&e.0)))?;
    let name = m.campaign.name.trim().to_owned();
    let key = m.campaign.key.clone();
    if key != folder {
        return Err((name, format!("its key is {key}, but it is saved as {folder}")));
    }
    // These keys name the games' own campaigns in progress, saves and co-op.
    if cl::GAMES.contains(&key.as_str()) {
        return Err((name, format!("the key {key} is the game's own campaign")));
    }
    if let Some(other) = taken.iter().find(|t| t.campaign.key == key) {
        return Err((name, format!("{} already has the key {key}", other.campaign.name.trim())));
    }
    let missing = keep_playable(&mut m, stored, disc_has);
    if m.levels.is_empty() {
        return Err((name, format!("none of its maps is installed: {}", missing.join(", "))));
    }
    for l in &mut m.levels {
        let Some(folder) = level_store(&key, l) else {
            // A mission of Halo 2's shows its own picture.
            l.picture.get_or_insert_with(|| l.map.clone());
            continue;
        };
        let fits = stored
            .get(folder)
            .and_then(|s| s.get(&l.map))
            .is_some_and(|s| s.open.len() < cl::PATH_LEN && s.open.is_ascii() && !s.open.contains('\0'));
        if !fits {
            return Err((name, format!("{}: its start path does not fit", l.map)));
        }
    }
    Ok((m, missing))
}

#[cfg(test)]
mod tests {
    use super::super::{MAX_ADDED, Refused, boot_state, build_installed, installed_all};
    use super::*;
    use crate::new_maps::tests::store_level_in;
    use std::path::PathBuf;

    struct Data(PathBuf);
    impl Data {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("h2-packaged-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        /// An invented package holding `campaigns`, `(folder, text)`.
        fn package(&self, id: &str, campaigns: &[(&str, &str)]) {
            let dir = self.0.join(local::DIR).join(id);
            let mut text = format!("[package]\nformat = 1\nid = \"{id}\"\nname = \"Package {id}\"\n");
            for (key, manifest) in campaigns {
                let source = format!("{DIR}{key}/{}", cl::MANIFEST_FILE);
                text += &format!("\n[[item]]\nkind = \"data\"\nsource = \"{source}\"\n");
                std::fs::create_dir_all(dir.join(&source).parent().unwrap()).unwrap();
                std::fs::write(dir.join(&source), manifest).unwrap();
            }
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("package.toml"), text).unwrap();
        }
    }
    impl Drop for Data {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const NIGHT: &str = r#"format = 1
[campaign]
key = "night"
name = "Night Shift"

[[level]]
map = "05a_deltaapproach"
name = "Second"
game = "halo2"

[[level]]
map = "a10"
name = "First of the ring"
game = "halo1"
difficulty = "legendary"
skulls = ["iron"]
coop = 2
start = 3
end = "tv_escape"

[[level]]
map = "zz_nowhere"
name = "Not here"
game = "halo2"
"#;

    fn disc(map: &str) -> bool {
        map.starts_with('0')
    }

    #[test]
    fn a_packaged_campaign_is_listed_in_its_order_with_its_settings() {
        let data = Data::new("list");
        store_level_in(&data.0, "halo1", "a10", "campaign", "disc", r"levels\a10\a10");
        data.package("mine", &[("night", NIGHT)]);
        assert!(any(&data.0));
        let all = installed_all(&data.0, &disc);
        assert!(all.refused.is_empty(), "{:?}", all.refused);
        assert!(all.lines.iter().any(|l| l.contains("Night Shift") && l.contains("zz_nowhere")), "{:?}", all.lines);
        let keys: Vec<&str> = all.campaigns.iter().map(|m| m.campaign.key.as_str()).collect();
        assert_eq!(keys, ["halo1", "night"], "beside the import's own, which has the same level");
        let built = build_installed(&data.0, &all.campaigns, &[1], &[0x65]).unwrap();
        let night = built.iter().find(|b| b.key == "night").unwrap();
        let maps: Vec<&str> = night.levels.iter().map(|l| l.map.as_str()).collect();
        assert_eq!(maps, ["05a_deltaapproach", "a10"], "in the campaign's order");
        assert!(night.levels[0].map_id < night.levels[1].map_id, "the game plays them in that order");
        assert_eq!(night.levels[0].scenario, r"scenarios\solo\05a_deltaapproach\05a_deltaapproach");
        assert_eq!(night.levels[0].picture.as_deref(), Some("05a_deltaapproach"));
        assert!(night.levels[0].setup.is_empty());
        assert_eq!(night.levels[1].scenario, r"levels\a10\halo1_a10");
        let setup = &night.levels[1].setup;
        assert_eq!((setup.difficulty, setup.coop, setup.start), (Some(3), Some(2), Some(3)));
        assert_eq!((setup.skulls.as_slice(), setup.end.as_deref()), (&[11][..], Some("tv_escape")));
        // The command line's level name still means the game's own.
        let r = crate::level_boot::campaign_request(&built, "a10", Default::default()).unwrap();
        assert_eq!(r.campaign, built.iter().find(|b| b.key == "halo1").unwrap().campaign_id);
    }

    #[test]
    fn a_bad_campaign_is_refused_by_name_and_takes_no_other_with_it() {
        let data = Data::new("refuse");
        let named = |key: &str, name: &str| NIGHT.replace("\"night\"", &format!("\"{key}\"")).replace("Night Shift", name);
        data.package("a", &[("night", NIGHT), ("broken", "format = 1\ncolour = 2\n")]);
        data.package(
            "b",
            &[
                ("night", &named("night", "Another Night")),
                ("moved", &named("elsewhere", "Moved")),
                ("halo1", &named("halo1", "Mine Now")),
                ("empty", &named("empty", "Empty").replace("05a_deltaapproach", "zz_gone")),
                ("moon", &named("moon", "Moon").replace("\"iron\"", "\"moon\"")),
            ],
        );
        let all = installed_all(&data.0, &disc);
        assert_eq!(all.campaigns.len(), 1);
        assert_eq!(all.campaigns[0].campaign.name, "Night Shift");
        let why = |name: &str| &all.refused.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("{name}: {:?}", all.refused)).why;
        assert!(why("broken").contains("colour") && why("broken").contains("Package a"));
        assert!(why("Another Night").contains("Night Shift already has the key night"));
        assert!(why("Moved").contains("saved as moved"));
        assert!(why("Mine Now").contains("game's own"));
        assert!(why("Empty").contains("zz_gone"));
        assert!(why("moon").contains("no skull"));
        assert_eq!(all.refused.len(), 6);
        for r in &all.refused {
            assert!(all.lines.iter().any(|l| l.contains(&r.name) && l.contains(&r.why)), "{} is not in the log", r.name);
        }
    }

    #[test]
    fn campaigns_past_the_lists_room_are_refused_by_name() {
        let data = Data::new("room");
        let long = |key: &str| {
            let mut t = format!("format = 1\n[campaign]\nkey = \"{key}\"\nname = \"Long {key}\"\n");
            for i in 0..cl::MAX_LEVELS {
                t += &format!("[[level]]\nmap = \"0{key}{i}\"\nname = \"m{i}\"\n");
            }
            t
        };
        let (a, b, c) = (long("a"), long("b"), long("c"));
        data.package("p", &[("a", &a), ("b", &b), ("c", &c), ("night", NIGHT)]);
        let all = installed_all(&data.0, &disc);
        let names: Vec<&str> = all.campaigns.iter().map(|m| m.campaign.name.as_str()).collect();
        assert_eq!(names, ["Long a", "Long b", "Night Shift"], "one that still fits is listed");
        assert_eq!(all.refused.len(), 1);
        assert!(all.refused[0].name == "Long c" && all.refused[0].why.contains(&MAX_ADDED.to_string()));
    }

    /// With no disc to read the menu still opens, and says nothing is there.
    #[test]
    fn without_a_disc_the_menu_opens_with_halo_2_alone() {
        let data = Data::new("nodisc");
        data.package("mine", &[("night", NIGHT)]);
        let state = boot_state(&data.0, &data.0.join("no.iso"), true).unwrap();
        assert!(state.built.is_empty());
        assert_eq!(state.selection.refused, Vec::<Refused>::new());
    }
}
