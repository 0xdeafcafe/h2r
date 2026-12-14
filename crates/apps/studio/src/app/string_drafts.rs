//! Unsaved string edits, owned by the app: the Text pane and the agent API
//! (`strings.set {stage: true}`, `strings.draft.*`) draft into it, and a
//! switch of map, language or package never drops one. A draft is keyed by
//! map, language, string id and the package a save writes to
//! (docs/apps/studio/agent-api/agent-api-extensions.md, "Strings").

use std::collections::BTreeMap;

/// One drafted string: the map and language it is for, the id in the
/// canonical hex `strings.list` gives, and the package a save writes to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DraftKey {
    pub map: String,
    pub language: String,
    pub id: String,
    pub package: String,
}

/// Which drafts to read, save or discard: every field set must match.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftFilter {
    pub map: Option<String>,
    pub language: Option<String>,
    pub id: Option<String>,
    pub package: Option<String>,
}

impl DraftFilter {
    pub fn is_empty(&self) -> bool {
        self.map.is_none() && self.language.is_none() && self.id.is_none() && self.package.is_none()
    }

    pub fn matches(&self, key: &DraftKey) -> bool {
        let is = |want: &Option<String>, have: &str| want.as_deref().is_none_or(|w| w == have);
        is(&self.map, &key.map)
            && is(&self.language, &key.language)
            && is(&self.id, &key.id)
            && is(&self.package, &key.package)
    }
}

/// The drafts of one map, language and package: one row of the
/// unsaved-edits list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftGroup {
    pub map: String,
    pub language: String,
    pub package: String,
}

impl DraftGroup {
    /// The filter that picks this group's drafts.
    pub fn filter(&self) -> DraftFilter {
        DraftFilter {
            map: Some(self.map.clone()),
            language: Some(self.language.clone()),
            package: Some(self.package.clone()),
            id: None,
        }
    }
}

#[derive(Default)]
pub struct StringDrafts {
    drafts: BTreeMap<DraftKey, String>,
    /// The group Review in the unsaved-edits list asked the Strings page
    /// to show, until the page takes it (`ui::text`).
    pub show: Option<DraftGroup>,
    /// The group the Strings page lists (its map, language and package),
    /// set each frame the page draws its list: what File > Save and Cmd+S
    /// write there (`App::save_shown_strings`). **Save all** on the page
    /// writes the rest.
    pub listed: Option<DraftGroup>,
    /// Bumped by each string write (`strings.set`, `strings.reset`,
    /// `strings.draft.save`): the Strings page lists again when it moves,
    /// so a save from the menu or the agent API never leaves the old text
    /// showing.
    revision: u64,
}

impl StringDrafts {
    pub fn set(&mut self, key: DraftKey, text: String) {
        self.drafts.insert(key, text);
    }

    pub fn get(&self, key: &DraftKey) -> Option<&str> {
        self.drafts.get(key).map(String::as_str)
    }

    /// Drop one draft; whether there was one.
    pub fn remove(&mut self, key: &DraftKey) -> bool {
        self.drafts.remove(key).is_some()
    }

    pub fn len(&self) -> usize {
        self.drafts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.drafts.is_empty()
    }

    /// A string write landed: the listings read before it are out of date.
    pub fn wrote(&mut self) {
        self.revision += 1;
    }

    /// How many string writes have landed: a listing read at another
    /// revision is out of date.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The drafts `filter` matches, in key order.
    pub fn matching(&self, filter: &DraftFilter) -> Vec<(DraftKey, String)> {
        self.drafts
            .iter()
            .filter(|(k, _)| filter.matches(k))
            .map(|(k, t)| (k.clone(), t.clone()))
            .collect()
    }

    /// How many drafts `filter` matches.
    pub fn count(&self, filter: &DraftFilter) -> usize {
        self.drafts.keys().filter(|k| filter.matches(k)).count()
    }

    /// The drafts by map, language and package, with how many each holds,
    /// in key order: the rows of the unsaved-edits list
    /// (`app/pending_edits.rs`) and the Strings banner.
    pub fn groups(&self) -> Vec<(DraftGroup, usize)> {
        let mut out: Vec<(DraftGroup, usize)> = Vec::new();
        for key in self.drafts.keys() {
            let group = DraftGroup { map: key.map.clone(), language: key.language.clone(), package: key.package.clone() };
            match out.iter_mut().find(|(g, _)| *g == group) {
                Some((_, n)) => *n += 1,
                None => out.push((group, 1)),
            }
        }
        out
    }

    /// Drop the drafts `filter` matches; how many went.
    pub fn discard(&mut self, filter: &DraftFilter) -> usize {
        let before = self.drafts.len();
        self.drafts.retain(|k, _| !filter.matches(k));
        before - self.drafts.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(map: &str, language: &str, package: &str) -> DraftKey {
        DraftKey {
            map: map.into(),
            language: language.into(),
            id: "0x08000001".into(),
            package: package.into(),
        }
    }

    #[test]
    fn a_draft_is_keyed_by_map_language_id_and_package() {
        let mut d = StringDrafts::default();
        d.set(key("a", "en", "scratch"), "one".into());
        d.set(key("a", "fr", "scratch"), "deux".into());
        d.set(key("b", "en", "scratch"), "three".into());
        d.set(key("a", "en", "mine"), "four".into());
        assert_eq!(d.len(), 4);
        assert_eq!(d.get(&key("a", "en", "scratch")), Some("one"));
        d.set(key("a", "en", "scratch"), "uno".into());
        assert_eq!(d.len(), 4);
        assert_eq!(d.get(&key("a", "en", "scratch")), Some("uno"));
    }

    #[test]
    fn a_filter_picks_drafts_and_discard_takes_only_those() {
        let mut d = StringDrafts::default();
        d.set(key("a", "en", "scratch"), "one".into());
        d.set(key("a", "fr", "scratch"), "deux".into());
        d.set(key("b", "en", "scratch"), "three".into());
        let a = DraftFilter { map: Some("a".into()), ..Default::default() };
        assert_eq!(d.count(&a), 2);
        assert_eq!(d.matching(&a).len(), 2);
        let fr = DraftFilter { map: Some("a".into()), language: Some("fr".into()), ..Default::default() };
        assert_eq!(d.discard(&fr), 1);
        assert_eq!(d.len(), 2);
        assert!(DraftFilter::default().is_empty());
        assert_eq!(d.discard(&DraftFilter::default()), 2);
        assert!(d.is_empty());
    }

    #[test]
    fn groups_count_drafts_by_map_language_and_package() {
        let mut d = StringDrafts::default();
        d.set(key("a", "en", "scratch"), "one".into());
        d.set(DraftKey { id: "0x08000002".into(), ..key("a", "en", "scratch") }, "two".into());
        d.set(key("a", "fr", "scratch"), "deux".into());
        d.set(key("a", "en", "mine"), "mine".into());
        let groups = d.groups();
        let count = |map: &str, language: &str, package: &str| {
            groups
                .iter()
                .find(|(g, _)| g.map == map && g.language == language && g.package == package)
                .map(|(_, n)| *n)
        };
        assert_eq!(groups.len(), 3);
        assert_eq!(count("a", "en", "scratch"), Some(2));
        assert_eq!(count("a", "fr", "scratch"), Some(1));
        assert_eq!(count("a", "en", "mine"), Some(1));
        let (en, _) = groups.iter().find(|(g, n)| g.package == "scratch" && *n == 2).unwrap();
        assert_eq!(d.discard(&en.filter()), 2);
        assert_eq!(d.len(), 2);
    }
}
