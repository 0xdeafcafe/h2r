//! Tag candidates in Go to anything. The extracted tree can exist without
//! a mounted source, and a mounted map can be searched before extraction.
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ::workspace::GameSet;
use tags::repo::TagKey;

use super::{Action, App, Kind, Palette, assets};
use crate::app::{
    disc::DiscAction,
    disc_search::{DiscTag, Query},
    tag_api,
};

struct TreeTag {
    name: String,
    group: String,
    maps: BTreeSet<String>,
}

pub(crate) struct QuickTags(BTreeMap<TagKey, TreeTag>);

impl QuickTags {
    pub fn read(root: &Path, set: &GameSet) -> Self {
        let mut tags = assets::tree(root).unwrap_or_default();
        for (key, _) in assets::overlay(set).added {
            tags.entry(key).or_default();
        }
        Self(
            tags.into_iter()
                .map(|(key, versions)| {
                    let tag = TreeTag {
                        name: tag_api::path_name(&key.path, key.group),
                        group: crate::app::kinds::group_id(key.group),
                        maps: versions.into_values().flatten().collect(),
                    };
                    (key, tag)
                })
                .collect(),
        )
    }

    pub fn search(&self, app: &App, text: &str, out: &mut Palette) {
        let query = Query::parse(text, false);
        let mut ranked = Vec::new();
        let mut cache = app.disc_index.borrow_mut();
        let index = cache.index(app);
        for tag in &index.rows {
            let Some(score) = query.score(&tag.name, &tag.path, &tag.group, &tag.map) else {
                continue;
            };
            let extracted = tags::defs::parse_fourcc(&format!("{:4}", tag.group))
                .and_then(|group| self.0.get(&TagKey::new(group, &tag.path)));
            if extracted.is_some_and(|t| t.maps.iter().any(|m| m.eq_ignore_ascii_case(&tag.map))) {
                continue;
            }
            ranked.push((
                (Reverse(score), &tag.name, &tag.path, tag.map.as_str()),
                Hit::Mounted(tag),
            ));
        }
        for (key, tag) in &self.0 {
            let map = app
                .loaded_map()
                .filter(|m| {
                    query.includes_map(m) && tag.maps.iter().any(|v| v.eq_ignore_ascii_case(m))
                })
                .or_else(|| {
                    tag.maps
                        .iter()
                        .map(String::as_str)
                        .find(|m| query.includes_map(m))
                });
            if !tag.maps.is_empty() && map.is_none() {
                continue;
            }
            let map_name = map.unwrap_or_default();
            let score = query
                .score(&tag.name, &key.path, &tag.group, map_name)
                // Go to anything also accepts the browser kind, e.g. "Maps".
                .or_else(|| {
                    query.score(&tag.name, assets::kind_of(&tag.group), &tag.group, map_name)
                });
            if let Some(score) = score {
                ranked.push((
                    (Reverse(score), &tag.name, &key.path, map_name),
                    Hit::Extracted(key, tag, map),
                ));
            }
        }
        out.count(Kind::Tag, ranked.len());
        // Only construct detail lines and navigation actions for the visible results.
        if ranked.len() > super::PALETTE_LIMIT {
            ranked.select_nth_unstable_by(super::PALETTE_LIMIT, |a, b| a.0.cmp(&b.0));
            ranked.truncate(super::PALETTE_LIMIT);
        }
        ranked.sort_by(|a, b| a.0.cmp(&b.0));
        for ((_, name, path, _), hit) in ranked {
            let (detail, action) = match hit {
                Hit::Mounted(t) => (
                    format!("{} · {path} · {}", t.group, t.map),
                    Action::Disc(DiscAction::Open {
                        map: t.map.clone(),
                        tag: map::TagId(t.tag),
                        field: None,
                    }),
                ),
                Hit::Extracted(key, t, map) => (
                    format!("{} · {path}", t.group),
                    Action::OpenAsset {
                        asset: assets::tag_id(key),
                        map: map.map(str::to_owned),
                    },
                ),
            };
            out.push_row(Kind::Tag, name.clone(), detail, action);
        }
    }
}

enum Hit<'a> {
    Mounted(&'a DiscTag),
    Extracted(&'a TagKey, &'a TreeTag, Option<&'a str>),
}
