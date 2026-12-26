//! The skull sets of the installed packages (docs/extensions/game/skulls.md,
//! "Skull sets"; the file: `content::skull_set`, saved by Studio), and the
//! one a profile plays the campaign with.
//!
//! A profile picks a set on the Skulls page. The set then decides which
//! skulls a campaign start turns on in place of the profile's own choices,
//! found or not, and how strong our skulls are ([`Dials`]). In co-op over
//! Live the host's session tells its guests the strengths; the co-op probe
//! on System Link, where no message carries them, plays them as usual. The pick is the
//! profile's `campaign.skull_set` ([`KEY`]), the set's file by package.
//!
//! A set that does not parse is listed by name with the reason and cannot
//! be picked. A picked set that is gone or broken is named on the page, on
//! Review Mission and in the log; the profile's own skulls are used.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use content::package::local;
use content::skull_set::{self, SkullSet};
use settings::Store;

use crate::skulls;
use crate::skulls_custom::Dials;
use crate::ui_kit::picker::Pick;
use crate::ui_kit::text_fit;

/// A profile's picked set: `package/source` ([`local::DataFile::name`]);
/// empty or absent for none.
pub const KEY: &str = "campaign.skull_set";
/// The row and the picker.
pub const LABEL: &str = "Skull Set";
pub const NONE: &str = "None";
/// The row's description with none picked.
pub const HELP: &str = "A package's own choice of skulls, in place of the ones below.";
/// What the row says of a picked set that is not used, and the picker
/// before the name of one that cannot be.
pub const REFUSED: &str = "Refused";

/// A set that can be played.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// Its file, `package/source`: what a pick is kept as.
    pub id: String,
    /// The package's display name.
    pub package: String,
    pub set: SkullSet,
}

impl Listed {
    /// The skulls it turns on, as indices of `skulls::SKULLS`, rising.
    pub fn on(&self) -> Vec<usize> {
        let mut on: Vec<usize> =
            self.set.on.iter().filter_map(|k| skull_set::KEYS.iter().position(|key| key == k)).collect();
        on.sort_unstable();
        on
    }
    /// The picker's line on it.
    fn about(&self) -> String {
        let on = self.on();
        let labels: Vec<&str> = on.iter().map(|&i| skulls::SKULLS[i].label).collect();
        let skulls = match labels.len() {
            0 => "no skulls".to_owned(),
            1..=4 => labels.join(", "),
            n => format!("{n} skulls"),
        };
        let about = self.set.description.as_deref().map_or(String::new(), |d| format!(" {d}"));
        format!("{skulls}, from {}.{about}", self.package)
    }
}

/// A set that cannot be played, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub id: String,
    pub why: String,
}

/// What the packages hold, in their load order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sets {
    pub sets: Vec<Listed>,
    pub refused: Vec<Refused>,
    /// What could not be read at all, for the log.
    pub problems: Vec<String>,
}

/// The set a profile plays with.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice<'a> {
    None,
    Set(&'a Listed),
    /// Picked, and not playable: its name and why.
    Refused(String, String),
}

impl Sets {
    /// The sets of the packages under `data_root` that are on.
    pub fn read(data_root: &Path) -> Sets {
        let files = local::data_files(data_root, &skull_set::is_source);
        let mut out = Sets { problems: files.problems, ..Sets::default() };
        for f in files.files {
            let id = f.name();
            match f.text.and_then(|t| SkullSet::parse(&t).map_err(|e| local::plain(&e.0))) {
                Ok(set) => out.sets.push(Listed { id, package: f.title, set }),
                Err(why) => out.refused.push(Refused { id, why }),
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.sets.is_empty() && self.refused.is_empty()
    }

    /// The set kept as `id`.
    pub fn choice(&self, id: &str) -> Choice<'_> {
        if id.is_empty() {
            return Choice::None;
        }
        if let Some(s) = self.sets.iter().find(|s| s.id == id) {
            return Choice::Set(s);
        }
        let why = self
            .refused
            .iter()
            .find(|r| r.id == id)
            .map_or_else(|| "the set is not here".to_owned(), |r| r.why.clone());
        Choice::Refused(short(id).to_owned(), why)
    }

    /// The set `profile` picked.
    pub fn of(&self, store: &Store, profile: &str) -> Choice<'_> {
        match store.profile_text(profile, KEY) {
            Ok(id) => self.choice(id.as_deref().unwrap_or("")),
            Err(why) => Choice::Refused(KEY.to_owned(), why),
        }
    }

    /// How strong our skulls are for `profiles`: the first set picked among
    /// them says.
    pub fn dials(&self, store: &Store, profiles: &[String]) -> Dials {
        profiles
            .iter()
            .find_map(|p| match self.of(store, p) {
                Choice::Set(s) => Some(Dials::of(&s.set)),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// The row's text for `profile`: the set's name, or that it is not used.
    pub fn row(&self, store: &Store, profile: &str) -> String {
        let value = match self.of(store, profile) {
            Choice::None => NONE.to_owned(),
            Choice::Set(s) => s.set.name.clone(),
            Choice::Refused(..) => REFUSED.to_owned(),
        };
        text_fit::line(&format!("{LABEL}: {value}"), text_fit::ROW)
    }

    /// The row's description for `profile`.
    pub fn help(&self, store: &Store, profile: &str) -> String {
        let text = match self.of(store, profile) {
            Choice::None => HELP.to_owned(),
            Choice::Set(s) => format!("{} The skulls below are not used.", s.about()),
            Choice::Refused(name, why) => format!("{name} is not used: {why}. The skulls below apply."),
        };
        text_fit::paragraph(&text, text_fit::SUMMARY, 5).replace('\n', " ")
    }

    /// The picker for `profile`: none, then each package's sets, then the
    /// refused ones, which say why and cannot be chosen.
    pub fn pick(&self, store: &Arc<Store>, profile: &str) -> Pick {
        let chosen = store.profile_text(profile, KEY).ok().flatten().unwrap_or_default();
        // (id, name, line, refused)
        let mut rows = vec![(String::new(), NONE.to_owned(), "The skulls you turned on yourself.".to_owned(), false)];
        rows.extend(self.sets.iter().map(|s| (s.id.clone(), s.set.name.clone(), s.about(), false)));
        let refused = |id: &str, why: &str| {
            let package = id.split('/').next().unwrap_or(id);
            (id.to_owned(), format!("{REFUSED}: {}", short(id)), format!("Package {package}: {why}."), true)
        };
        rows.extend(self.refused.iter().map(|r| refused(&r.id, &r.why)));
        if !rows.iter().any(|r| r.0 == chosen) {
            rows.push(refused(&chosen, "the set is not here"));
        }
        let current = rows.iter().position(|r| r.0 == chosen).unwrap_or(0);
        let ids: Vec<(String, String)> = rows.iter().map(|r| (r.0.clone(), r.1.clone())).collect();
        let (store, profile) = (Arc::clone(store), profile.to_owned());
        let fit = |t: &str| text_fit::paragraph(t, text_fit::SUMMARY, 6).replace('\n', " ");
        Pick::new(
            LABEL,
            rows.iter().map(|r| text_fit::line(&r.1, text_fit::ROW)).collect(),
            current,
            "Which skulls a campaign starts with.",
            Arc::new(move |i: usize| {
                let Some((id, name)) = ids.get(i) else {
                    return format!("skull set: no choice {i}");
                };
                match store.profile_text_set(&profile, KEY, id) {
                    Ok(None) => format!("skull set: {name} for {profile}"),
                    Ok(Some(why)) => format!("skull set: {name} for {profile}; not saved: {why}"),
                    Err(e) => format!("skull set: {name} for {profile} not kept: {e}"),
                }
            }),
        )
        .details(rows.iter().map(|r| fit(&r.2)).collect())
        .blocked(rows.iter().map(|r| r.3).collect())
    }

    /// What the log says of `profiles`' picks as a campaign starts.
    pub fn lines(&self, store: &Store, profiles: &[String]) -> Vec<String> {
        profiles
            .iter()
            .filter_map(|p| match self.of(store, p) {
                Choice::None => None,
                Choice::Set(s) => Some(format!("skull set: {p} plays {:?} ({})", s.set.name, s.id)),
                Choice::Refused(name, why) => {
                    Some(format!("skull set: {name} REFUSED for {p}: {why}; {p}'s own skulls are used"))
                }
            })
            .collect()
    }
}

/// A set's file name without its extension, `hard-landing`.
fn short(id: &str) -> &str {
    let file = id.rsplit('/').next().unwrap_or(id);
    file.strip_suffix(skull_set::EXT).and_then(|s| s.strip_suffix('.')).unwrap_or(file)
}

static ROOT: OnceLock<PathBuf> = OnceLock::new();
static INSTALLED: Mutex<Option<Arc<Sets>>> = Mutex::new(None);

/// Says where the packages are, reads their sets and logs what they hold.
pub fn prepare(data_root: &Path) {
    let _ = ROOT.set(data_root.to_path_buf());
    let sets = refresh();
    for p in &sets.problems {
        logging::warn!(target: "skulls", "skull sets: {p}");
    }
    for r in &sets.refused {
        logging::warn!(target: "skulls", "skull set {} REFUSED: {}", r.id, r.why);
    }
    if !sets.sets.is_empty() {
        let names: Vec<&str> = sets.sets.iter().map(|s| s.set.name.as_str()).collect();
        logging::info!(target: "skulls", "{} skull sets: {}", names.len(), names.join(", "));
    }
}

/// The installed sets as last read; none before [`prepare`].
pub fn installed() -> Arc<Sets> {
    INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Reads them again: as the Skulls page opens and a campaign starts, so a
/// set saved in Studio meanwhile is there.
pub fn refresh() -> Arc<Sets> {
    let sets = ROOT.get().map_or_else(Arc::default, |root| Arc::new(Sets::read(root)));
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&sets));
    sets
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const LANDING: &str = "kit/skulls/hard-landing.skulls.toml";
    pub(crate) const BROKEN: &str = "kit/skulls/broken.skulls.toml";

    /// A data folder with an invented package: two sets, and one naming a
    /// skull there is not.
    struct Data(PathBuf);
    impl Drop for Data {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn data(name: &str) -> Data {
        let root = std::env::temp_dir().join(format!("h2-skull-sets-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pkg = root.join("packages/kit");
        std::fs::create_dir_all(pkg.join("skulls")).unwrap();
        let mut manifest =
            "[package]\nformat = 1\nid = \"kit\"\nname = \"The Kit\"\n".to_owned();
        for (file, text) in [
            (
                "hard-landing",
                "format = 1\nname = \"Hard landing\"\ndescription = \"Falls hurt.\"\n\
                 on = [\"iron\", \"fall_damage\"]\n[tuning.fall_damage]\nfall_safe = 2.0\n",
            ),
            ("feather", "format = 1\nname = \"Feather\"\non = [\"low_gravity\"]\n"),
            ("broken", "format = 1\nname = \"Broken\"\non = [\"no_such_skull\"]\n"),
        ] {
            std::fs::write(pkg.join(format!("skulls/{file}.skulls.toml")), text).unwrap();
            manifest.push_str(&format!(
                "\n[[item]]\nkind = \"data\"\nsource = \"skulls/{file}.skulls.toml\"\n"
            ));
        }
        std::fs::write(pkg.join("package.toml"), manifest).unwrap();
        Data(root)
    }

    pub(crate) fn sets(name: &str) -> Sets {
        Sets::read(&data(name).0)
    }

    fn store() -> Arc<Store> {
        Arc::new(Store::defaults(crate::setting_defs::ALL))
    }

    fn chief() -> Vec<String> {
        vec!["Chief".to_owned()]
    }

    #[test]
    fn a_packages_sets_are_listed_and_a_broken_one_refused_by_name() {
        let s = sets("listed");
        assert_eq!(s.problems, Vec::<String>::new());
        let names: Vec<&str> = s.sets.iter().map(|s| s.set.name.as_str()).collect();
        assert_eq!(names, ["Hard landing", "Feather"], "in the package's order");
        assert_eq!((s.sets[0].id.as_str(), s.sets[0].package.as_str()), (LANDING, "The Kit"));
        assert_eq!(s.sets[0].on(), [11, 17]);
        assert_eq!(s.refused.len(), 1);
        assert_eq!(s.refused[0].id, BROKEN);
        assert!(s.refused[0].why.contains("no_such_skull"), "{}", s.refused[0].why);
        assert!(Sets::read(Path::new("/no/such/data")).is_empty());
    }

    #[test]
    fn a_picked_set_decides_the_skulls_and_their_strength() {
        let (s, st) = (sets("picked"), store());
        skulls::record_pickup(&st, &chief(), 0);
        skulls::record_pickup(&st, &chief(), 16);
        let on = |set: skulls::Set| (0..skulls::COUNT).filter(|&i| set[i]).collect::<Vec<_>>();
        // None: what the player found and turned on.
        assert_eq!(on(skulls::selection_with(&st, &chief(), &s).unwrap()), [0]);
        assert_eq!(skulls::custom_selection_with(&st, &chief(), &s), [16]);
        assert_eq!(s.dials(&st, &chief()), Dials::default());
        // The set, found or not.
        let pick = s.pick(&st, "Chief");
        assert_eq!(pick.values, ["None", "Hard landing", "Feather", "Refused: broken"]);
        assert_eq!((pick.current, pick.blocked.clone()), (0, vec![false, false, false, true]));
        assert!(pick.line(1).contains("Iron, Fall Damage, from The Kit. Falls hurt."), "{}", pick.line(1));
        assert!(pick.line(3).contains("no_such_skull"), "{}", pick.line(3));
        assert_eq!((pick.set)(1), "skull set: Hard landing for Chief");
        assert_eq!(on(skulls::selection_with(&st, &chief(), &s).unwrap()), [11]);
        assert_eq!(skulls::custom_selection_with(&st, &chief(), &s), [17]);
        assert_eq!(s.dials(&st, &chief()).fall_safe, 2.0);
        assert_eq!(s.row(&st, "Chief"), "Skull Set: Hard landing");
        assert_eq!(s.pick(&st, "Chief").current, 1);
        // A second player keeps their own, on with the first's.
        skulls::record_pickup(&st, &["Arbiter".to_owned()], 7);
        let both = ["Arbiter".to_owned(), "Chief".to_owned()];
        assert_eq!(on(skulls::selection_with(&st, &both, &s).unwrap()), [7, 11]);
        assert_eq!(s.dials(&st, &both).fall_safe, 2.0);
        // Back to none: their own again.
        (s.pick(&st, "Chief").set)(0);
        assert_eq!(on(skulls::selection_with(&st, &chief(), &s).unwrap()), [0]);
    }

    #[test]
    fn a_picked_set_that_is_gone_or_broken_is_named_everywhere() {
        let (s, st) = (sets("gone"), store());
        skulls::record_pickup(&st, &chief(), 0);
        for (id, name, why) in [
            (BROKEN, "broken", "no_such_skull"),
            ("old/skulls/lost.skulls.toml", "lost", "the set is not here"),
        ] {
            st.profile_text_set("Chief", KEY, id).unwrap();
            assert_eq!(s.row(&st, "Chief"), "Skull Set: Refused");
            assert!(s.help(&st, "Chief").contains(name), "{}", s.help(&st, "Chief"));
            let line = s.lines(&st, &chief()).remove(0);
            assert!(line.contains("REFUSED") && line.contains(name) && line.contains(why), "{line}");
            let pick = s.pick(&st, "Chief");
            assert!(pick.is_blocked(pick.current));
            assert_eq!(pick.values[pick.current], format!("Refused: {name}"));
            assert!(skulls::selection_with(&st, &chief(), &s).unwrap()[0], "their own skulls");
            assert_eq!(s.dials(&st, &chief()), Dials::default());
        }
    }
}
