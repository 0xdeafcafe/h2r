//! The closure preflight of "New from this" and "Bring into"
//! (docs/tools/workspace/tag-workspace.md, "New from this and Bring into"): what a tag brings
//! into a map before anything is written.
//!
//! [`reach`] walks the tags a root names, breadth first, and stops at a tag
//! the map holds (the map's own is reused, and what it reaches is the map's).
//! Each tag it passes is a [`Reached`]: added, with the bytes of its local raw
//! resources and the shared-cache pointers it keeps, or held. What cannot be
//! added is listed with the reason, the way the build refuses it:
//!
//! | Blocker | Why |
//! |---|---|
//! | missing | no layer holds a tag something names |
//! | refused | an alias, a tag held with losses, or a BSP region |
//! | silent | a converted `snd!` whose stored tag carries no samples ([`crate::take_sounds`]) |
//!
//! A raw resource that points into `single_player_shared.map` is kept as that
//! pointer when the map is multiplayer; whether a multiplayer session reads
//! it is a check on the game, listed here as a note.
use std::collections::{BTreeSet, VecDeque};

use map::ResourceFile;
use serde::Serialize;
use tags::repo::{Body, Origin, Region, TagKey, TagSource};

use crate::edits::key_text;
use crate::take_sounds::SND;

/// One tag a walk passed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reached {
    /// `<group>:<path>`.
    pub tag: String,
    /// What names it first (`None` for a root).
    pub named_by: Option<String>,
    /// The map holds it: it is reused and not walked.
    pub held: bool,
    /// Bytes of its local raw resources, which are copied in.
    pub raw_bytes: u64,
    /// Raw resources it keeps as pointers into the shared caches.
    pub shared_pointers: usize,
    /// Of them, those into `single_player_shared.map`.
    pub campaign_shared: usize,
}

/// The closure of some roots over a map's tags.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Reach {
    /// Roots first, then breadth first.
    pub tags: Vec<Reached>,
    /// What cannot be added, each with the tag that names it.
    pub blockers: Vec<String>,
    /// What to check on the game after the build.
    pub notes: Vec<String>,
}

impl Reach {
    /// Tags that would be written.
    pub fn added(&self) -> impl Iterator<Item = &Reached> {
        self.tags.iter().filter(|t| !t.held)
    }

    pub fn added_count(&self) -> usize {
        self.added().count()
    }

    pub fn held_count(&self) -> usize {
        self.tags.iter().filter(|t| t.held).count()
    }

    pub fn raw_bytes(&self) -> u64 {
        self.added().map(|t| t.raw_bytes).sum()
    }

    /// Whether the tags can be written.
    pub fn ok(&self) -> bool {
        self.blockers.is_empty()
    }

    /// The edit strip's line: `adds 14 tags (2 MB of raw copied, 3 shared
    /// pointers), reuses 6 the map holds`; or why not.
    pub fn summary(&self) -> String {
        let n = self.added_count();
        let plural = |n: usize| if n == 1 { "tag" } else { "tags" };
        let mut s = format!("adds {n} {}", plural(n));
        let (bytes, shared) = (
            self.raw_bytes(),
            self.added().map(|t| t.shared_pointers).sum::<usize>(),
        );
        let mut parts = Vec::new();
        if bytes > 0 {
            parts.push(format!("{} of raw copied", size_text(bytes)));
        }
        if shared > 0 {
            parts.push(format!("{shared} shared pointers"));
        }
        if !parts.is_empty() {
            s.push_str(&format!(" ({})", parts.join(", ")));
        }
        let held = self.held_count();
        if held > 0 {
            s.push_str(&format!(", reuses {held} the map holds"));
        }
        if !self.blockers.is_empty() {
            s.push_str(&format!(
                "; cannot be written: {} blocker{}",
                self.blockers.len(),
                if self.blockers.len() == 1 { "" } else { "s" }
            ));
        }
        s
    }
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} KB", bytes.div_ceil(1 << 10))
    }
}

fn count_raws(t: &tags::repo::Tree, reached: &mut Reached) {
    for r in &t.raws {
        match r.origin {
            Origin::Local => reached.raw_bytes += u64::from(r.len),
            Origin::External { file, .. } => {
                reached.shared_pointers += 1;
                if file == ResourceFile::SinglePlayerShared {
                    reached.campaign_shared += 1;
                }
            }
        }
    }
}

/// "New from this": the closure of a copy `to` of tag `like`. The copy is
/// one tag written (its raw resources are the original's); what it names
/// is walked as [`reach`] does. A group with no definition cannot be copied
/// as data.
pub fn copy_reach(
    src: &mut dyn TagSource,
    like: &TagKey,
    to: &TagKey,
    held: &BTreeSet<TagKey>,
) -> Result<Reach, String> {
    let Some(tag) = src.read(like).map_err(|e| format!("reading {}: {e}", key_text(like)))? else {
        return Err(format!("{} is in no layer: there is nothing to copy", key_text(like)));
    };
    if held.contains(to) {
        return Err(format!("{} is in the map already: a copy needs a free path", key_text(to)));
    }
    let mut copy = Reached {
        tag: key_text(to),
        named_by: None,
        held: false,
        raw_bytes: 0,
        shared_pointers: 0,
        campaign_shared: 0,
    };
    let mut blockers = Vec::new();
    match &tag.body {
        Body::Tree(t) if t.losses.is_empty() && t.region != Region::Bsp => count_raws(t, &mut copy),
        _ => blockers.push(format!("{}: not held exactly: a copy cannot be made of it", key_text(like))),
    }
    if crate::edit::def_of(like.group).is_err() {
        blockers.push(format!(
            "{}: its group has no definition, so it cannot be copied as data",
            key_text(like)
        ));
    }
    let refs: Vec<TagKey> = tag.references();
    let mut out = reach(src, &refs, held)?;
    out.blockers.splice(0..0, blockers);
    out.notes.clear();
    let shared = copy.campaign_shared + out.added().map(|t| t.campaign_shared).sum::<usize>();
    out.tags.insert(0, copy);
    if shared > 0 {
        out.notes.push(format!(
            "{shared} raw resources point into single_player_shared.map: check them on a game of the map"
        ));
    }
    Ok(out)
}

/// The closure of `roots` read from `src`, over a map that holds `held`.
pub fn reach(src: &mut dyn TagSource, roots: &[TagKey], held: &BTreeSet<TagKey>) -> Result<Reach, String> {
    let mut out = Reach::default();
    let mut seen: BTreeSet<TagKey> = BTreeSet::new();
    let mut todo: VecDeque<(TagKey, Option<TagKey>)> = roots.iter().map(|k| (k.clone(), None)).collect();
    let mut campaign_shared = 0usize;
    while let Some((key, from)) = todo.pop_front() {
        if !seen.insert(key.clone()) {
            continue;
        }
        let named_by = from.as_ref().map(key_text);
        let mut reached = Reached {
            tag: key_text(&key),
            named_by: named_by.clone(),
            held: held.contains(&key),
            raw_bytes: 0,
            shared_pointers: 0,
            campaign_shared: 0,
        };
        if reached.held {
            out.tags.push(reached);
            continue;
        }
        let by = named_by.map(|n| format!(" (named by {n})")).unwrap_or_default();
        let Some(tag) = src.read(&key).map_err(|e| format!("reading {}: {e}", key_text(&key)))? else {
            out.blockers.push(format!("{} is in no layer{by}", key_text(&key)));
            continue;
        };
        match &tag.body {
            Body::Alias { .. } => {
                out.blockers
                    .push(format!("{}: an alias, which has no bytes of its own{by}", key_text(&key)));
                continue;
            }
            Body::Tree(t) if !t.losses.is_empty() || t.region == Region::Bsp => {
                out.blockers.push(format!(
                    "{}: not held exactly ({}){by}",
                    key_text(&key),
                    if t.losses.is_empty() { "a BSP region".to_owned() } else { t.losses.join("; ") }
                ));
                continue;
            }
            Body::Tree(t) => count_raws(t, &mut reached),
        }
        if key.group == SND && level_store::key::Game::of_key(&key).is_some() && level_store::payload_of(&tag).is_none() {
            out.blockers.push(format!(
                "{}: its samples are not in the store: convert its level again{by}",
                key_text(&key)
            ));
        }
        campaign_shared += reached.campaign_shared;
        for r in tag.references() {
            if !seen.contains(&r) {
                todo.push_back((r, Some(key.clone())));
            }
        }
        out.tags.push(reached);
    }
    if campaign_shared > 0 {
        out.notes.push(format!(
            "{campaign_shared} raw resources point into single_player_shared.map: check them on a game of the map"
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use map::FourCC;
    use tags::repo::{LooseTag, Node, RawRes, Tree, Value};

    use super::*;
    use crate::authored::InMemory;

    fn key(group: &[u8; 4], path: &str) -> TagKey {
        TagKey::new(FourCC(*group), path)
    }

    fn tag(key: TagKey, refs: &[TagKey], raws: Vec<RawRes>) -> LooseTag {
        let n = refs.len().max(1) as u32 * 4;
        LooseTag {
            key,
            body: Body::Tree(Tree {
                region: Region::Metadata,
                format: Default::default(),
                nodes: vec![Node {
                    bytes: vec![0; n as usize],
                    count: 1,
                    size: n,
                    align: 4,
                    fields: refs
                        .iter()
                        .enumerate()
                        .map(|(i, k)| (i as u32 * 4, Value::Ref(k.clone())))
                        .collect(),
                }],
                raws,
                losses: Vec::new(),
            }),
        }
    }

    fn raw(origin: Origin, len: u32) -> RawRes {
        RawRes { origin, len, hash: [len as u8; 32] }
    }

    fn source(tags: Vec<LooseTag>) -> InMemory {
        InMemory(tags.into_iter().map(|t| (t.key.clone(), t)).collect::<BTreeMap<_, _>>())
    }

    #[test]
    fn the_walk_counts_what_is_added_and_stops_at_what_the_map_holds() {
        let (root, dep, shared, held) = (
            key(b"scen", "camp\\root"),
            key(b"bitm", "camp\\dep"),
            key(b"bitm", "camp\\shared"),
            key(b"jpt!", "map\\has"),
        );
        let mut src = source(vec![
            tag(root.clone(), &[dep.clone(), held.clone(), shared.clone()], Vec::new()),
            tag(dep.clone(), &[], vec![raw(Origin::Local, 3 << 20)]),
            tag(
                shared.clone(),
                &[],
                vec![raw(Origin::External { file: ResourceFile::SinglePlayerShared, offset: 0 }, 9)],
            ),
        ]);
        let r = reach(&mut src, &[root], &BTreeSet::from([held.clone()])).unwrap();
        assert!(r.ok(), "{r:?}");
        assert_eq!((r.added_count(), r.held_count()), (3, 1));
        assert_eq!(r.raw_bytes(), 3 << 20);
        assert_eq!(r.tags[0].tag, "scen:camp\\root");
        assert_eq!(r.tags[1].named_by.as_deref(), Some("scen:camp\\root"));
        assert_eq!(
            r.summary(),
            "adds 3 tags (3.0 MB of raw copied, 1 shared pointers), reuses 1 the map holds"
        );
        assert_eq!(r.notes.len(), 1);
    }

    /// A 3D sky preset's far model (`sky-light`'s `far`): Studio takes its
    /// object tag into a map that lacks it, and the closure is the model,
    /// its shaders and bitmaps; what the map holds already is reused.
    #[test]
    fn a_far_models_closure_is_its_model_shaders_and_bitmaps() {
        let (scen, hlmt, mode, shad, bitm, held) = (
            key(b"scen", "scenarios\\objects\\capital_ship\\capital_ship"),
            key(b"hlmt", "scenarios\\objects\\capital_ship\\capital_ship"),
            key(b"mode", "scenarios\\objects\\capital_ship\\capital_ship"),
            key(b"shad", "scenarios\\objects\\capital_ship\\shaders\\hull"),
            key(b"bitm", "scenarios\\objects\\capital_ship\\bitmaps\\hull"),
            key(b"bitm", "globals\\default_bump"),
        );
        let mut src = source(vec![
            tag(scen.clone(), std::slice::from_ref(&hlmt), Vec::new()),
            tag(hlmt.clone(), std::slice::from_ref(&mode), Vec::new()),
            tag(mode.clone(), std::slice::from_ref(&shad), vec![raw(Origin::Local, 1 << 20)]),
            tag(shad.clone(), &[bitm.clone(), held.clone()], Vec::new()),
            tag(bitm.clone(), &[], vec![raw(Origin::Local, 2 << 20)]),
        ]);
        let r = reach(&mut src, &[scen], &BTreeSet::from([held])).unwrap();
        assert!(r.ok(), "{:?}", r.blockers);
        let added: Vec<&str> = r.added().map(|t| t.tag.as_str()).collect();
        assert_eq!(added.len(), 5, "{added:?}");
        for k in [&hlmt, &mode, &shad, &bitm] {
            assert!(added.contains(&key_text(k).as_str()), "{added:?}");
        }
        assert_eq!((r.held_count(), r.raw_bytes()), (1, 3 << 20));
    }

    #[test]
    fn a_missing_tag_a_loss_and_a_silent_sound_block_the_write_by_name() {
        let (root, gone, lossy, sound, silent) = (
            key(b"scen", "camp\\root"),
            key(b"scen", "camp\\gone"),
            key(b"scen", "camp\\lossy"),
            key(b"snd!", "camp\\voice"),
            key(b"snd!", "halo1\\sound\\silent"),
        );
        let mut bad = tag(lossy.clone(), &[], Vec::new());
        if let Body::Tree(t) = &mut bad.body {
            t.losses.push("a field left empty".into());
        }
        let mut src = source(vec![
            tag(root.clone(), &[gone, lossy, sound.clone(), silent.clone()], Vec::new()),
            bad,
            // Halo 2's is placed from its map's gestalt.
            tag(sound, &[], Vec::new()),
            tag(silent, &[], Vec::new()),
        ]);
        let r = reach(&mut src, &[root], &BTreeSet::new()).unwrap();
        assert!(!r.ok());
        assert_eq!(r.blockers.len(), 3, "{:?}", r.blockers);
        assert!(r.blockers.iter().any(|b| b.contains("camp\\gone is in no layer (named by scen:camp\\root)")));
        assert!(r.blockers.iter().any(|b| b.contains("not held exactly (a field left empty)")));
        assert!(r.blockers.iter().any(|b| b.contains("halo1\\sound\\silent: its samples are not in the store")));
        assert!(r.summary().ends_with("3 blockers"), "{}", r.summary());
    }
}
