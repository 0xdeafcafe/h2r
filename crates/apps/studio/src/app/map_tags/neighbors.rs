//! The neighbors of one tag, for the Map tags list's Related and Similar
//! arrangements (docs/apps/studio/frame.md, "Map tags").
use std::collections::{HashMap, HashSet};

use map::TagId;
use scenario_edit::Scenario;

use crate::app::TagDoc;
use crate::app::tag_doc::TagEntry;
use crate::app::tag_tree::leaf;

/// The most similar tags listed.
const SIMILAR: usize = 100;
/// The least score that lists a tag: more than two shared folders.
const ENOUGH: u32 = 3;

/// A tag one reference away, and the fields that hold the reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relation {
    pub id: TagId,
    pub via: Vec<String>,
}

impl Relation {
    /// The first fields by name, the rest counted.
    pub fn via_text(&self) -> String {
        match self.via.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            [first, rest @ ..] => format!("{first} +{}", rest.len()),
        }
    }
}

/// The direct references of a tag, both ways.
#[derive(Debug, Default)]
pub struct Related {
    pub uses: Vec<Relation>,
    pub used_by: Vec<Relation>,
    /// The walk of the tag's own fields stopped early.
    pub incomplete: bool,
}

/// What `id` refers to, in field order, and what refers to it, in tag order.
pub fn related(doc: &TagDoc, scenario: Option<&Scenario>, id: TagId) -> Related {
    let own = doc.tag_refs(id, scenario);
    let uses = gather(own.links.iter().filter(|l| l.tag != id).map(|l| (l.tag, l.via.clone())));
    // `uses` walks outward through every referrer; the direct ones are those
    // whose own fields name the tag. The scenario's are the session's.
    let mut near: Vec<TagId> = crate::app::tag_api::uses(doc, scenario, id).tags.iter().map(|u| u.tag).collect();
    if let Some(scenario) = scenario
        && !near.contains(&scenario.tag)
    {
        near.push(scenario.tag);
    }
    near.sort_by_key(|t| t.0);
    let used_by = gather(near.into_iter().filter(|&from| from != id).flat_map(|from| {
        let links = doc.tag_refs(from, scenario).links;
        links.into_iter().filter(|l| l.tag == id).map(move |l| (from, l.via))
    }));
    Related { uses, used_by, incomplete: own.incomplete }
}

/// One relation per tag, in first-seen order.
fn gather(links: impl Iterator<Item = (TagId, String)>) -> Vec<Relation> {
    let mut at = HashMap::new();
    let mut out: Vec<Relation> = Vec::new();
    for (id, via) in links {
        let i = *at.entry(id).or_insert_with(|| {
            out.push(Relation { id, via: Vec::new() });
            out.len() - 1
        });
        if !out[i].via.contains(&via) {
            out[i].via.push(via);
        }
    }
    out
}

/// A tag that resembles the anchor, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Similar {
    pub id: TagId,
    pub score: u32,
    pub why: String,
}

/// The words of a tag's name: parts of the leaf longer than one letter that
/// are not numbers.
fn words(path: &str) -> HashSet<String> {
    leaf(path)
        .split(['_', ' ', '-'])
        .filter(|w| w.len() > 1 && !w.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_ascii_lowercase)
        .collect()
}

fn folders(path: &str) -> Vec<String> {
    let mut parts: Vec<String> = path.split(['\\', '/']).map(str::to_ascii_lowercase).collect();
    parts.pop();
    parts
}

/// The tags of the anchor's group that share name words, folders or
/// dependencies (`refs`) with it, best first; never the anchor. A word or a
/// dependency most of the group has says nothing and is left out.
pub fn similar(anchor: TagId, tags: &[TagEntry], refs: impl Fn(TagId) -> Vec<TagId>) -> Vec<Similar> {
    let Some(of) = tags.iter().find(|t| t.id == anchor) else { return Vec::new() };
    let peers: Vec<&TagEntry> = tags.iter().filter(|t| t.group == of.group && t.id != anchor).collect();
    let of_words = words(&of.name);
    let of_folders = folders(&of.name);
    let of_refs: HashSet<TagId> = refs(anchor).into_iter().collect();
    let shared: Vec<(Vec<String>, Vec<TagId>)> = peers
        .iter()
        .map(|t| {
            let mut common: Vec<String> = words(&t.name).intersection(&of_words).cloned().collect();
            common.sort();
            // With nothing to share, the walk of the peer is skipped.
            let mut deps: Vec<TagId> = if of_refs.is_empty() {
                Vec::new()
            } else {
                let theirs: HashSet<TagId> = refs(t.id).into_iter().collect();
                theirs.intersection(&of_refs).copied().collect()
            };
            deps.sort_by_key(|d| d.0);
            (common, deps)
        })
        .collect();
    let mut word_holders: HashMap<&str, usize> = HashMap::new();
    let mut dep_holders: HashMap<TagId, usize> = HashMap::new();
    for (common, deps) in &shared {
        for w in common {
            *word_holders.entry(w).or_default() += 1;
        }
        for &d in deps {
            *dep_holders.entry(d).or_default() += 1;
        }
    }
    let telling = |holders: usize| peers.len() < 8 || holders * 2 <= peers.len();
    let name_of = |id: TagId| tags.iter().find(|t| t.id == id).map(|t| leaf(&t.name));

    let mut out: Vec<(u32, &str, Similar)> = peers
        .iter()
        .zip(&shared)
        .filter_map(|(t, (common, deps))| {
            let mut score = 0;
            let mut why = Vec::new();
            let named: Vec<&str> = common.iter().map(String::as_str).filter(|w| telling(word_holders[w])).collect();
            if !named.is_empty() {
                score += 4 * named.len() as u32;
                why.push(format!("name {}", named.join(", ")));
            }
            let theirs = folders(&t.name);
            let same = theirs.iter().zip(&of_folders).take_while(|(a, b)| a == b).count();
            if same == of_folders.len() && same == theirs.len() && same > 0 {
                score += 3;
                why.push("same folder".to_owned());
            } else if same > 1 {
                score += same as u32 - 1;
                why.push(format!("under {}", theirs[..same].join("\\")));
            }
            let deps: Vec<TagId> = deps.iter().copied().filter(|d| telling(dep_holders[d])).collect();
            if let Some(first) = deps.first() {
                score += 3 * deps.len().min(3) as u32;
                let more = if deps.len() > 1 { format!(" +{}", deps.len() - 1) } else { String::new() };
                why.push(format!("shares {}{more}", name_of(*first).unwrap_or("a tag")));
            }
            (score >= ENOUGH).then(|| (score, t.name.as_str(), Similar { id: t.id, score, why: why.join(" · ") }))
        })
        .collect();
    out.sort_by(|(a, x, _), (b, y, _)| b.cmp(a).then_with(|| x.cmp(y)));
    out.into_iter().take(SIMILAR).map(|(.., s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_doc::Access;

    fn entry(id: u32, group: &[u8; 4], name: &str) -> TagEntry {
        TagEntry {
            id: TagId(id),
            group: map::FourCC(*group),
            name: name.into(),
            address: 0,
            size: 0,
            access: Access::Edit,
            bsp: None,
            elsewhere: None,
            format: Default::default(),
        }
    }

    #[test]
    fn similar_tags_share_a_type_and_say_why() {
        let tags = vec![
            entry(1, b"weap", "objects\\weapons\\rifle\\battle_rifle"),
            entry(2, b"weap", "objects\\weapons\\rifle\\beam_rifle"),
            entry(3, b"weap", "objects\\weapons\\pistol\\magnum"),
            entry(4, b"weap", "objects\\vehicles\\warthog\\gun"),
            entry(5, b"mode", "objects\\weapons\\rifle\\battle_rifle"),
            entry(6, b"weap", "other\\carbine"),
            entry(9, b"snd!", "sound\\fire"),
        ];
        // Only the carbine shares a dependency with the anchor.
        let refs = |id: TagId| match id.0 {
            1 | 6 => vec![TagId(9)],
            _ => Vec::new(),
        };
        let found = similar(TagId(1), &tags, refs);
        let ids: Vec<u32> = found.iter().map(|s| s.id.0).collect();
        // Never itself, never another type; a weapon folder alone is one
        // shared level too few.
        assert_eq!(ids, [2, 6]);
        assert_eq!(found[0].why, "name rifle · same folder");
        assert_eq!(found[1].why, "shares fire");
        assert!(similar(TagId(99), &tags, refs).is_empty());
    }

    #[test]
    fn a_word_most_of_the_type_has_says_nothing() {
        let tags: Vec<TagEntry> = (0..10).map(|i| entry(i, b"bitm", &format!("a{i}\\thing_diffuse"))).collect();
        assert!(similar(TagId(0), &tags, |_| Vec::new()).iter().all(|s| !s.why.contains("diffuse")));
    }

    #[test]
    fn related_tags_are_one_reference_away_each_way() {
        let dir = std::env::temp_dir().join(format!("h2-editor-neighbors-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (app, ..) = crate::app::tag_tests::app(&dir);
        let weap = crate::app::tag_tests::weap_id();
        let kit = scenario_edit::fixture::id(3);
        let of_weapon = related(&app.tags, app.session.scenario(), weap);
        let used = of_weapon.uses.iter().find(|r| r.id == kit).expect("the weapon names the kit");
        assert!(!used.via_text().is_empty());
        let of_kit = related(&app.tags, app.session.scenario(), kit);
        assert!(of_kit.used_by.iter().any(|r| r.id == weap));
        assert!(of_kit.used_by.iter().all(|r| r.id != kit));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
