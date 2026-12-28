//! An immutable, typed name index for level and game type script editors.
//! Names carry the data needed to display, resolve or open their definitions.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use memchr::memmem::Finder;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A definition in the live level or an asset that the editor can open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Level {
        block: String,
        indices: Vec<usize>,
    },
    Tag {
        class: String,
        path: String,
        /// The map or package that supplies it, when it is outside the level.
        source: Option<String>,
    },
    StringId {
        id: u32,
    },
    TextKey {
        list: String,
        key: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name {
    pub name: String,
    /// Semantic kind, including the class of a tag, for the editor's icon.
    pub kind: String,
    pub detail: String,
    pub target: Option<Target>,
    /// The word a compiler writes for this name, when its encoding is known.
    pub value: Option<u32>,
}

#[derive(Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Group {
    /// Absence is an error only when this source has read the whole group.
    authoritative: bool,
    entries: Vec<Name>,
    #[serde(skip)]
    folded: Vec<String>,
}

impl Group {
    fn prepare(&mut self) {
        let mut pairs: Vec<_> = std::mem::take(&mut self.entries)
            .into_iter()
            .filter(|entry| !entry.name.is_empty())
            .map(|entry| (entry.name.to_lowercase(), entry))
            .collect();
        // Stable: the open level wins over later sources for the same name.
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs.dedup_by(|a, b| a.0 == b.0);
        (self.folded, self.entries) = pairs.into_iter().unzip();
    }
}

#[derive(Default)]
pub struct Builder(BTreeMap<String, Group>);

impl Builder {
    /// Marks a kind as read in full, even if it has no entries.
    pub fn declare(&mut self, kind: &str) {
        self.0.entry(kind.to_owned()).or_default().authoritative = true;
    }

    pub fn add(&mut self, kind: &str, name: Name) {
        self.0
            .entry(kind.to_owned())
            .or_default()
            .entries
            .push(name);
    }

    pub fn finish(mut self) -> Index {
        for group in self.0.values_mut() {
            group.prepare();
        }
        Index { groups: Arc::new(self.0), level: None }
    }
}

/// A snapshot of the editor's names. Cloning it shares the prepared search data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    groups: Arc<BTreeMap<String, Group>>,
    /// What a person calls the level the names are of, when it is known.
    level: Option<Arc<str>>,
}

impl Serialize for Index {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.groups.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Index {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeMap::deserialize(deserializer).map(|groups| Builder(groups).finish())
    }
}

impl Index {
    /// The same names, said to be of the level called `name`.
    pub fn of_level(self, name: &str) -> Self {
        Self { level: (!name.is_empty()).then(|| name.into()), ..self }
    }

    /// `on Coagulation`, or `on this level` when it has no name here.
    pub fn on_level(&self) -> String {
        format!("on {}", self.level.as_deref().unwrap_or("this level"))
    }

    pub fn same_snapshot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.groups, &other.groups) && self.level == other.level
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// Whether a missing entry of this kind can be diagnosed.
    pub fn has_kind(&self, kind: &str) -> bool {
        self.groups.get(kind).is_some_and(|group| group.authoritative)
    }

    pub fn groups(&self) -> impl Iterator<Item = (&str, &[Name])> {
        self.groups
            .iter()
            .map(|(key, group)| (key.as_str(), group.entries.as_slice()))
    }

    pub fn get(&self, kind: &str, name: &str) -> Option<&Name> {
        let group = self.groups.get(kind)?;
        let at = group.folded.binary_search(&name.to_lowercase()).ok()?;
        group.entries.get(at)
    }

    /// Case-insensitive substring matching, with names already used nearby
    /// first (closest use first). Prefixes precede other matches within the
    /// remaining names. Only the returned rows need formatting or cloning.
    pub fn search(&self, kind: &str, query: &str, nearby: &[&str], limit: usize) -> Vec<&Name> {
        let Some(group) = self.groups.get(kind) else {
            return Vec::new();
        };
        let query = query.to_lowercase();
        let finder = Finder::new(query.as_bytes());
        let mut out = Vec::new();
        let mut used = HashMap::new();
        for word in nearby {
            let Ok(at) = group.folded.binary_search(&word.to_lowercase()) else {
                continue;
            };
            if out.len() == limit {
                return out;
            }
            if finder.find(group.folded[at].as_bytes()).is_some() && used.insert(at, ()).is_none() {
                out.push(&group.entries[at]);
            }
        }
        let start = group.folded.partition_point(|entry| entry < &query);
        let mut end = start;
        while end < group.entries.len()
            && group.folded[end].starts_with(&query)
            && out.len() < limit
        {
            if used.is_empty() || !used.contains_key(&end) {
                out.push(&group.entries[end]);
            }
            end += 1;
        }
        let other = (0..start).chain(end..group.entries.len());
        for at in other.take_while(|_| !query.is_empty()) {
            if out.len() == limit {
                break;
            }
            if finder.find(group.folded[at].as_bytes()).is_some()
                && (used.is_empty() || !used.contains_key(&at))
            {
                out.push(&group.entries[at]);
            }
        }
        out
    }

    /// A few matching entries per display kind outside the expected groups.
    /// Aliases of the same symbol appear once, regardless of how many
    /// language types accept them.
    pub fn related(&self, query: &str, expected: &[&str], listed: &[&str]) -> Vec<&Name> {
        const PER_KIND: usize = 6;
        const MAX_ROWS: usize = 60;
        if query.chars().count() < 2 {
            return Vec::new();
        }
        let query = query.replace('\\', "/").to_lowercase();
        let finder = Finder::new(query.as_bytes());
        let mut seen: std::collections::HashSet<_> = listed.iter().map(|n| n.to_lowercase()).collect();
        let mut count = HashMap::new();
        let mut out = Vec::new();
        for (key, group) in self.groups.iter() {
            if expected.contains(&key.as_str()) || key.starts_with("rules:label:")
                || matches!(key.as_str(), "rules:tag" | "object_list")
            {
                continue;
            }
            for (folded, name) in group.folded.iter().zip(&group.entries) {
                if finder.find(folded.as_bytes()).is_none() {
                    continue;
                }
                let of_kind = count.entry(name.kind.as_str()).or_insert(0);
                if *of_kind < PER_KIND && seen.insert(folded.clone()) {
                    out.push(name);
                    *of_kind += 1;
                    if out.len() == MAX_ROWS {
                        return out;
                    }
                }
            }
        }
        out
    }

    /// The same kind's nearest real name. ASCII letters compare without case.
    pub fn nearest(&self, kind: &str, name: &str) -> Option<&Name> {
        let group = self.groups.get(kind)?;
        let name: Vec<_> = name.to_lowercase().chars().collect();
        let mut previous = vec![0; name.len() + 1];
        let mut current = previous.clone();
        let mut best = None;
        let mut score = usize::MAX;
        for (candidate, entry) in group.folded.iter().zip(&group.entries) {
            if name.len().abs_diff(candidate.chars().count()) >= score {
                continue;
            }
            for (column, n) in previous.iter_mut().enumerate() {
                *n = column;
            }
            for (row, letter) in candidate.chars().enumerate() {
                current[0] = row + 1;
                for (column, &other) in name.iter().enumerate() {
                    current[column + 1] = (previous[column] + usize::from(letter != other))
                        .min(previous[column + 1] + 1)
                        .min(current[column] + 1);
                }
                std::mem::swap(&mut previous, &mut current);
            }
            let distance = previous[name.len()];
            if distance < score {
                best = Some(entry);
                score = distance;
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;
    use std::time::{Duration, Instant};

    fn add(builder: &mut Builder, kind: &str, name: impl Into<String>) {
        builder.add(
            kind,
            Name {
                name: name.into(),
                kind: kind.into(),
                detail: "Test entry".into(),
                target: Some(Target::StringId { id: 1 }),
                value: Some(1),
            },
        );
    }

    #[test]
    fn typed_substrings_rank_by_use_then_prefix_and_keep_the_definition() {
        let mut builder = Builder::default();
        for name in ["Café", "CAFÉ", "CAFÉ Door", "East Café", "West Café"] {
            add(&mut builder, "string_id", name);
        }
        add(&mut builder, "volume", "Café");
        builder.declare("string_id");
        let index = builder.finish();
        let rows = index.search("string_id", "CAFÉ", &["WEST CAFÉ", "West Café"], 4);
        assert_eq!(
            rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["West Café", "Café", "CAFÉ Door", "East Café"]
        );
        assert_eq!(index.get("volume", "café").unwrap().target, rows[0].target);
        assert_eq!(
            index.nearest("string_id", "east caff").unwrap().name,
            "East Café"
        );
        assert!(index.has_kind("string_id"));
        assert!(!index.has_kind("volume"));
        assert_eq!(
            index,
            serde_json::from_str::<Index>(&serde_json::to_string(&index).unwrap()).unwrap()
        );
    }

    #[test]
    fn related_names_exclude_expected_kinds_and_duplicate_spellings() {
        let mut builder = Builder::default();
        add(&mut builder, "ai", "roof_patrol");
        add(&mut builder, "trigger_volume", "roof_gate");
        add(&mut builder, "script", "open_roof");
        add(&mut builder, "rules:label:volume", "roof_gate");
        let index = builder.finish();
        let rows = index.related("ROOF", &["ai"], &["open_roof"]);
        assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["roof_gate"]);
        assert!(index.related("r", &["ai"], &[]).is_empty());
    }

    #[test]
    fn filters_twenty_thousand_string_ids_while_typing() {
        let mut builder = Builder::default();
        for i in 0..20_000 {
            add(&mut builder, "string_id", format!("level_{i:05}_caption"));
        }
        let index = builder.finish();
        // The middle substring has no prefix match, so the query scans the
        // whole group. Use the median to discount scheduler interruptions.
        let mut times = Vec::new();
        for _ in 0..9 {
            let start = Instant::now();
            let rows = index.search("string_id", black_box("07238_cap"), &[], 50);
            times.push(start.elapsed());
            assert_eq!(rows[0].name, "level_07238_caption");
            assert_eq!(rows.len(), 1);
        }
        times.sort_unstable();
        let median = times[times.len() / 2];
        eprintln!("20,000 string IDs · median {median:?}");
        // Five in the Studio people use. A test build is not optimised and a
        // shared runner is slow, so it is given more.
        let most = Duration::from_millis(if cfg!(debug_assertions) { 20 } else { 5 });
        assert!(median < most, "median {median:?}");
    }
}
