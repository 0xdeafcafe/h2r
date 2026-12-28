//! Tag candidates in the command pane. The extracted tree can exist without
//! a mounted source, and a mounted map can be searched before extraction.
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ::workspace::GameSet;
use tags::repo::TagKey;

use super::{Action, App, Entry, Kind, Palette, assets};
use crate::app::{
    disc::DiscAction,
    disc_search::{DiscTag, Query, letters, letters_of},
    tag_api,
};

pub(super) struct TreeTag {
    pub(super) name: String,
    pub(super) group: String,
    pub(super) maps: BTreeSet<String>,
    /// Of all a search reads of it, the browser's word for its kind too.
    letters: u64,
}

pub(crate) struct QuickTags(pub(super) BTreeMap<TagKey, TreeTag>);

/// Where a tag of `group` stands among others that a search finds as well
/// as it: what is driven, held or lived in first, then the other things a
/// level holds, then a model, then what those are made of.
pub(super) fn standing(group: &str) -> u8 {
    match group {
        "vehi" | "weap" | "bipd" => 0,
        "hlmt" => 2,
        _ => {
            let code = tags::defs::parse_fourcc(&format!("{group:4}"));
            if code.is_some_and(tags::object::is_object_group) { 1 } else { 3 }
        }
    }
}

impl QuickTags {
    pub fn read(root: &Path, set: &GameSet) -> Self {
        let mut tags = assets::tree(root).unwrap_or_default();
        for (key, _) in assets::overlay(set).added {
            tags.entry(key).or_default();
        }
        Self(
            tags.into_iter()
                .map(|(key, versions)| {
                    let (name, group) = (tag_api::path_name(&key.path, key.group), crate::app::kinds::group_id(key.group));
                    let tag = TreeTag {
                        letters: letters_of(&name, &key.path, &group) | letters(assets::kind_of(&group)),
                        name,
                        group,
                        maps: versions.into_values().flatten().collect(),
                    };
                    (key, tag)
                })
                .collect(),
        )
    }

    pub fn search(&self, app: &App, text: &str, out: &mut Palette) {
        let (total, hits) =
            self.matches(app, &Query::parse(text, false), None, super::PALETTE_LIMIT, None);
        out.count(Kind::Tag, total);
        out.entries
            .extend(hits.into_iter().map(|(_, _, entry)| entry));
    }

    /// Apply recency before truncating. Keys borrow the tag identity while
    /// ranking, so a broad search only allocates IDs and actions for its winners.
    /// With `only`, no other tag is a match.
    pub(super) fn matches(
        &self,
        app: &App,
        query: &Query,
        only: Option<&BTreeSet<TagKey>>,
        limit: usize,
        recent: Option<&[String]>,
    ) -> (usize, Vec<(i32, String, Entry)>) {
        let mut recent_tags: Vec<_> = recent
            .unwrap_or_default()
            .iter()
            .enumerate()
            .filter_map(|(rank, id)| {
                let (map, rest) = id.strip_prefix("tag:")?.split_once(':')?;
                let (group, path) = rest.split_once(':')?;
                Some(((map, group, path), super::bar::recent_bonus(rank)))
            })
            .collect();
        let mut ranked = Vec::new();
        let mut cache = app.disc_index.borrow_mut();
        let index = cache.index(app);
        if recent.is_some() {
            for (rank, (map, tag)) in app.disc_saved_tags(true, index).into_iter().enumerate() {
                if let Some(i) = index.row_for(&map, tag.0) {
                    let t = &index.rows[i];
                    recent_tags.push((
                        (t.map.as_str(), t.group.as_str(), t.path.as_str()),
                        super::bar::recent_bonus(rank),
                    ));
                }
            }
        }
        let bonus = |map: &str, group: &str, path: &str| {
            recent_tags
                .iter()
                .find(|(key, _)| *key == (map, group, path))
                .map_or(0, |(_, b)| *b)
        };
        for tag in &index.rows {
            if !query.may_find(tag.letters) {
                continue;
            }
            let Some(score) = query.score(&tag.name, &tag.path, &tag.group, &tag.map) else {
                continue;
            };
            let key = tags::defs::parse_fourcc(&format!("{:4}", tag.group)).map(|group| TagKey::new(group, &tag.path));
            if only.is_some_and(|only| key.as_ref().is_none_or(|key| !only.contains(key))) {
                continue;
            }
            let extracted = key.and_then(|key| self.0.get(&key));
            if extracted.is_some_and(|t| t.maps.iter().any(|m| m.eq_ignore_ascii_case(&tag.map))) {
                continue;
            }
            ranked.push((
                (
                    Reverse(score.saturating_add(bonus(&tag.map, &tag.group, &tag.path))),
                    standing(&tag.group),
                    &tag.name,
                    &tag.path,
                    tag.map.as_str(),
                ),
                Hit::Mounted(tag),
            ));
        }
        for (key, tag) in self.0.iter().filter(|(key, _)| only.is_none_or(|only| only.contains(*key))) {
            if !query.may_find(tag.letters) {
                continue;
            }
            // A tree tag may live in several maps. Honour its last actual
            // destination, then prefer the open map and finally the first name.
            let map = tag
                .maps
                .iter()
                .rev()
                .map(String::as_str)
                .filter(|m| query.includes_map(m))
                .max_by_key(|m| {
                    (
                        bonus(m, &tag.group, &key.path),
                        app.loaded_map()
                            .is_some_and(|open| open.eq_ignore_ascii_case(m)),
                    )
                });
            if !tag.maps.is_empty() && map.is_none() {
                continue;
            }
            let map_name = map.unwrap_or_default();
            let score = query
                .score(&tag.name, &key.path, &tag.group, map_name)
                // the command pane also accepts the browser kind, e.g. "Maps".
                .or_else(|| {
                    query.score(&tag.name, assets::kind_of(&tag.group), &tag.group, map_name)
                });
            if let Some(score) = score {
                ranked.push((
                    (
                        Reverse(score.saturating_add(bonus(map_name, &tag.group, &key.path))),
                        standing(&tag.group),
                        &tag.name,
                        &key.path,
                        map_name,
                    ),
                    Hit::Extracted(key, tag, map),
                ));
            }
        }
        let total = ranked.len();
        // Only construct detail lines and navigation actions for the visible results.
        if ranked.len() > limit {
            ranked.select_nth_unstable_by(limit, |a, b| a.0.cmp(&b.0));
            ranked.truncate(limit);
        }
        ranked.sort_by(|a, b| a.0.cmp(&b.0));
        let hits = ranked
            .into_iter()
            .map(|((Reverse(score), _, name, path, map), hit)| {
                let (group, detail, action) = match hit {
                    Hit::Mounted(t) => (
                        &t.group,
                        format!("{} · {path} · {}", t.group, t.map),
                        Action::Disc(DiscAction::Open {
                            map: t.map.clone(),
                            tag: map::TagId(t.tag),
                            field: None,
                        }),
                    ),
                    Hit::Extracted(key, t, map) => (
                        &t.group,
                        format!("{} · {path}", t.group),
                        Action::OpenAsset {
                            asset: assets::tag_id(key),
                            map: map.map(str::to_owned),
                        },
                    ),
                };
                (
                    score,
                    format!("tag:{map}:{group}:{path}"),
                    Entry {
                        kind: Kind::Tag,
                        label: name.clone(),
                        detail,
                        action,
                    },
                )
            })
            .collect();
        (total, hits)
    }
}

enum Hit<'a> {
    Mounted(&'a DiscTag),
    Extracted(&'a TagKey, &'a TreeTag, Option<&'a str>),
}
