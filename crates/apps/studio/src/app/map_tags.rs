//! The Map home's Map tags list (docs/apps/studio/frame.md, "Map tags"):
//! every tag the open map holds ([`super::TagDoc`]), its scenario among
//! them, arranged by tag group, by path, or around an anchor tag
//! ([`Arrange`]; [`neighbors`]). Classes (any number,
//! none is All) and words matched against the path or naming the type narrow
//! it, best names first in each group; **Find uses**
//! keeps only the tags that reach one tag (`tag_api::uses`). The window
//! (`ui/sidebar_tags.rs`) and `chain.layout {tags}` share this state.
use std::collections::{BTreeSet, HashSet};

use map::{FourCC, TagId};
use serde_json::{Value, json};
use tags::repo::TagKey;

use super::tag_doc::TagEntry;

pub mod neighbors;

/// How the list is arranged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arrange {
    /// One group per tag type.
    #[default]
    Type,
    /// The folders of the tags' paths.
    Path,
    /// What the anchor uses and what uses it.
    Related,
    /// Tags of the anchor's type that resemble it.
    Similar,
}

impl Arrange {
    pub const ALL: [Arrange; 4] = [Arrange::Type, Arrange::Path, Arrange::Related, Arrange::Similar];

    pub fn label(self) -> &'static str {
        match self {
            Arrange::Type => "Type",
            Arrange::Path => "Path",
            Arrange::Related => "Related",
            Arrange::Similar => "Similar",
        }
    }

    /// Whether the list is of an anchor tag's neighbors.
    pub fn anchored(self) -> bool {
        matches!(self, Arrange::Related | Arrange::Similar)
    }
}

/// A class of tags the list can be kept to: the groups it admits.
#[derive(Debug, PartialEq, Eq)]
pub struct Class {
    pub id: &'static str,
    pub label: &'static str,
    pub groups: &'static [[u8; 4]],
}

impl Class {
    pub fn holds(&self, group: FourCC) -> bool {
        self.groups.contains(&group.0)
    }

    /// Its icon's group: its first.
    pub fn group(&self) -> FourCC {
        FourCC(self.groups[0])
    }
}

/// The classes, in the order the menu lists them.
pub static CLASSES: [Class; 15] = [
    Class { id: "bitmap", label: "Bitmap", groups: &[*b"bitm"] },
    Class { id: "model", label: "Model", groups: &[*b"hlmt", *b"mode"] },
    Class { id: "shader", label: "Shader", groups: &[*b"shad", *b"stem", *b"spas", *b"vrtx", *b"pixl"] },
    Class { id: "biped", label: "Biped", groups: &[*b"bipd"] },
    Class { id: "weapon", label: "Weapon", groups: &[*b"weap"] },
    Class { id: "vehicle", label: "Vehicle", groups: &[*b"vehi"] },
    Class { id: "equipment", label: "Equipment", groups: &[*b"eqip"] },
    Class { id: "projectile", label: "Projectile", groups: &[*b"proj"] },
    Class { id: "scenery", label: "Scenery", groups: &[*b"scen", *b"bloc", *b"mach", *b"ctrl"] },
    Class { id: "effect", label: "Effect", groups: &[*b"effe", *b"jpt!", *b"deca", *b"cont", *b"ligh", *b"lens"] },
    Class { id: "particle", label: "Particle", groups: &[*b"prt3", *b"PRTM", *b"pmov"] },
    Class {
        id: "sound",
        label: "Sound",
        groups: &[
            *b"snd!", *b"lsnd", *b"ssce", *b"snde", *b"snmx", *b"sncl", *b"sfx+", *b"spk!", *b"ugh!", *b"adlg",
            *b"mdlg", *b"udlg",
        ],
    },
    Class { id: "animation", label: "Animation", groups: &[*b"jmad"] },
    Class { id: "collision", label: "Collision", groups: &[*b"coll", *b"phmo"] },
    Class { id: "structure", label: "Structure", groups: &[*b"scnr", *b"sbsp", *b"ltmp", *b"sky "] },
];

pub fn class(id: &str) -> Option<&'static Class> {
    CLASSES.iter().find(|c| c.id.eq_ignore_ascii_case(id))
}

/// The Map tags list's filters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapTags {
    /// The classes on, by [`Class::id`]; none on is All.
    pub classes: BTreeSet<&'static str>,
    /// Words that must all be in the tag's path or name its type.
    pub text: String,
    /// **Find uses**: only the tags that reach this one.
    pub uses_of: Option<TagId>,
    pub arrange: Arrange,
    /// The tag Related and Similar are about. It stays while its neighbors
    /// are previewed, until it is re-centered.
    pub anchor: Option<TagKey>,
}

impl MapTags {
    /// Whether the classes and the words let `t` through.
    pub fn admits(&self, t: &TagEntry) -> bool {
        let typed = self.classes.is_empty()
            || self.classes.iter().filter_map(|id| class(id)).any(|c| c.holds(t.group));
        typed
            && self.text.split_whitespace().all(|w| path_matches(&t.name, w) || type_matches(t.group, w))
    }

    /// Whether anything narrows the list.
    pub fn narrowed(&self) -> bool {
        !self.classes.is_empty() || !self.text.trim().is_empty() || self.uses_of.is_some()
    }

    /// A pick in the menu: All clears the classes, a class turns on or off.
    pub fn toggle(&mut self, id: Option<&'static str>) {
        match id {
            None => self.classes.clear(),
            Some(id) => {
                if !self.classes.remove(id) {
                    self.classes.insert(id);
                }
            }
        }
    }

    /// Set the classes from ids; an unknown id is named.
    pub fn set_classes<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
        let mut out = BTreeSet::new();
        for id in ids {
            if id.eq_ignore_ascii_case("all") {
                continue;
            }
            out.insert(class(id).ok_or_else(|| format!("unknown tag type {id:?}"))?.id);
        }
        self.classes = out;
        Ok(())
    }
}

/// Whether every whitespace-separated word of `text` is in `path`, case
/// and slash direction aside. No words matches all.
pub fn path_matches(path: &str, text: &str) -> bool {
    let path = path.to_ascii_lowercase().replace('/', "\\");
    text.split_whitespace()
        .all(|w| path.contains(&w.to_ascii_lowercase().replace('/', "\\")))
}

/// Whether `word` is the group's code, its word or its file extension,
/// case aside.
fn type_matches(group: FourCC, word: &str) -> bool {
    [Some(crate::app::kinds::normalise_group(&tags::defs::fourcc_text(group))), crate::app::kinds::group_word(group).map(str::to_owned), crate::app::kinds::extension_known(group).map(str::to_owned)]
        .into_iter()
        .flatten()
        .any(|name| name.trim_end().eq_ignore_ascii_case(word))
}

/// How well `path`'s name answers `text`, lower first: the name itself, its
/// start, a part of it, then only its folders.
fn name_rank(path: &str, text: &str) -> u8 {
    let name = super::tag_tree::leaf(path).to_ascii_lowercase();
    let words: Vec<String> = text.split_whitespace().map(str::to_ascii_lowercase).collect();
    if words.contains(&name) {
        0
    } else if words.iter().any(|w| name.starts_with(w.as_str())) {
        1
    } else if words.iter().any(|w| name.contains(w.as_str())) {
        2
    } else {
        3
    }
}

/// The list's count line: how many of the map's tags the filters let through.
pub fn count_text(shown: usize, total: usize) -> String {
    let grouped = crate::ui::library::grouped;
    format!("{} of {} tags", grouped(shown), grouped(total))
}

/// One group of the list: its tags, by index into the document, in path
/// order, or best names first while words filter it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub group: FourCC,
    pub tags: Vec<usize>,
}

/// The tags `view` admits (and that are in `only`, when given), grouped by
/// tag group, the groups in `label` order, then group code.
pub fn groups(tags: &[TagEntry], view: &MapTags, only: Option<&HashSet<TagId>>, label: impl Fn(FourCC) -> String) -> Vec<Group> {
    let hits: Vec<usize> = tags
        .iter()
        .enumerate()
        .filter(|(_, t)| only.is_none_or(|set| set.contains(&t.id)) && view.admits(t))
        .map(|(i, _)| i)
        .collect();
    let mut out: Vec<(String, Group)> = super::tag_tree::by_group(tags, &hits)
        .into_values()
        .filter_map(|mut list| {
            let group = tags[*list.first()?].group;
            if !view.text.trim().is_empty() {
                // Stable: equals keep path order.
                list.sort_by_key(|&i| name_rank(&tags[i].name, &view.text));
            }
            Some((label(group), Group { group, tags: list }))
        })
        .collect();
    out.sort_by(|(a, x), (b, y)| a.cmp(b).then_with(|| x.group.0.cmp(&y.group.0)));
    out.into_iter().map(|(_, g)| g).collect()
}

/// The tags of the placements `picked`: what the list marks for a
/// selection in the view.
pub fn placed(scenario: &scenario_edit::Scenario, picked: &[(scenario_edit::BlockKind, usize)]) -> HashSet<TagId> {
    picked
        .iter()
        .filter_map(|&(kind, i)| scenario.object_tag(kind, i))
        .filter(|r| !r.is_none())
        .map(|r| r.id)
        .collect()
}

/// A tag's size as the list's third column shows it.
pub fn size_text(bytes: u32) -> String {
    match bytes {
        0 => "—".into(),
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{:.1} KB", f64::from(b) / 1024.0),
        b => format!("{:.1} MB", f64::from(b) / (1024.0 * 1024.0)),
    }
}

/// The state as `chain.layout` answers it, with the groups listed when a
/// map's tags are given.
#[cfg(feature = "native")]
pub fn json(view: &MapTags, listed: Option<(&[TagEntry], &[Group], &dyn Fn(FourCC) -> String)>) -> Value {
    let mut v = json!({
        "types": view.classes.iter().collect::<Vec<_>>(),
        "text": view.text,
        "uses": view.uses_of.map(|id| format!("{:#010x}", id.0)),
        "view": view.arrange.label().to_ascii_lowercase(),
        "anchor": view.anchor.as_ref().map(::workspace::edits::key_text),
    });
    if let Some((tags, groups, label)) = listed {
        v["groups"] = groups
            .iter()
            .map(|g| json!({
                "group": crate::app::kinds::group_id(g.group),
                "label": label(g.group),
                "count": g.tags.len(),
                "first": g.tags.first().map(|&i| &tags[i].name),
            }))
            .collect();
        v["shown"] = json!(groups.iter().map(|g| g.tags.len()).sum::<usize>());
        v["total"] = json!(tags.len());
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_doc::Access;

    fn entry(id: u32, group: &[u8; 4], name: &str) -> TagEntry {
        TagEntry {
            id: TagId(id),
            group: FourCC(*group),
            name: name.into(),
            address: 0,
            size: 0,
            access: Access::Edit,
            bsp: None,
            elsewhere: None,
            format: Default::default(),
        }
    }

    fn tags() -> Vec<TagEntry> {
        vec![
            entry(1, b"weap", "objects\\weapons\\rifle\\battle_rifle"),
            entry(2, b"bitm", "objects\\weapons\\rifle\\bitmaps\\rifle_diffuse"),
            entry(3, b"bitm", "objects\\vehicles\\warthog\\bitmaps\\hull"),
            entry(4, b"hlmt", "objects\\vehicles\\warthog\\warthog"),
            entry(5, b"mode", "objects\\vehicles\\warthog\\warthog"),
            entry(6, b"snd!", "sound\\weapons\\rifle\\fire"),
            entry(7, b"bitm", "objects\\weapons\\rifle\\bitmaps\\rifle_bump"),
        ]
    }

    fn word(g: FourCC) -> String {
        crate::app::kinds::group_word(g).unwrap_or("?").to_owned()
    }

    fn names(tags: &[TagEntry], groups: &[Group]) -> Vec<(String, Vec<u32>)> {
        groups.iter().map(|g| (word(g.group), g.tags.iter().map(|&i| tags[i].id.0).collect())).collect()
    }

    #[test]
    fn every_tag_groups_by_type_in_label_then_path_order() {
        let tags = tags();
        let all = groups(&tags, &MapTags::default(), None, word);
        assert_eq!(
            names(&tags, &all),
            [
                ("Bitmap".into(), vec![3, 7, 2]),
                ("Model".into(), vec![4]),
                ("Render model".into(), vec![5]),
                ("Sound".into(), vec![6]),
                ("Weapon".into(), vec![1]),
            ]
        );
        assert_eq!(all.iter().map(|g| g.tags.len()).sum::<usize>(), tags.len());
    }

    #[test]
    fn chips_are_multi_select_and_words_match_the_path() {
        let tags = tags();
        let mut view = MapTags::default();
        view.toggle(Some("bitmap"));
        view.toggle(Some("model"));
        let shown = groups(&tags, &view, None, word);
        assert_eq!(names(&tags, &shown).iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["Bitmap", "Model", "Render model"]);
        // A word narrows within the chips; slashes either way.
        view.text = "Rifle bitmaps/".into();
        assert_eq!(names(&tags, &groups(&tags, &view, None, word)), [("Bitmap".into(), vec![7, 2])]);
        // Turning a chip off again, then All, leaves only the words.
        view.toggle(Some("bitmap"));
        assert!(groups(&tags, &view, None, word).is_empty());
        view.toggle(None);
        assert!(view.classes.is_empty());
        view.text = "rifle".into();
        assert_eq!(groups(&tags, &view, None, word).iter().map(|g| g.tags.len()).sum::<usize>(), 4);
        // Find uses keeps the referrers only.
        let only = HashSet::from([TagId(1), TagId(6)]);
        assert_eq!(names(&tags, &groups(&tags, &view, Some(&only), word)), [("Sound".into(), vec![6]), ("Weapon".into(), vec![1])]);
    }

    #[test]
    fn a_type_word_narrows_and_names_lead_their_group() {
        let mut tags = tags();
        tags.push(entry(8, b"bitm", "levels\\hull\\sky"));
        let mut view = MapTags { text: "warthog bitmap".into(), ..MapTags::default() };
        assert_eq!(names(&tags, &groups(&tags, &view, None, word)), [("Bitmap".into(), vec![3])]);
        // `hull` names one tag and only a folder of another, which follows.
        view.text = "hull".into();
        assert_eq!(names(&tags, &groups(&tags, &view, None, word)), [("Bitmap".into(), vec![3, 8])]);
        assert!(view.narrowed() && !MapTags::default().narrowed());
        assert_eq!(count_text(208, 7910), "208 of 7,910 tags");
    }

    #[test]
    fn chip_ids_and_the_switch_parse_or_are_named() {
        let mut view = MapTags::default();
        view.set_classes(["Weapon", "all", "sound"]).unwrap();
        assert_eq!(view.classes.iter().copied().collect::<Vec<_>>(), ["sound", "weapon"]);
        assert_eq!(view.set_classes(["sprite"]).unwrap_err(), "unknown tag type \"sprite\"");
        assert!(CLASSES.iter().all(|c| !c.groups.is_empty()));
        assert_eq!([size_text(0), size_text(512), size_text(2048)], ["—", "512 B", "2.0 KB"]);
    }
}
