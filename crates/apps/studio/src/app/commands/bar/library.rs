//! The heavy part of the command index. Keep one spelling for a tag
//! shared between levels. Resolve its best eligible copy only for a hit.
use super::*;
use crate::app::disc::DiscAction;
use std::collections::BTreeMap;

pub(super) struct LibraryInput {
    roots: ::workspace::project::Roots,
    maps: Vec<(String, disc_search::DocInput)>,
    registry: &'static tags::registry::Registry,
}

impl LibraryInput {
    pub(super) fn capture(app: &App) -> Self {
        Self {
            roots: app.project_roots(),
            maps: disc_search::map_names(app).into_iter().map(|name| {
                let input = disc_search::DocInput::capture(app, &name);
                (name, input)
            }).collect(),
            registry: app.tags.registry(),
        }
    }
}

struct Tag {
    name: String,
    group: String,
    // None is an extracted copy. A mounted copy needs its own datum.
    maps: Vec<(String, Option<map::TagId>)>,
}

impl Tag {
    fn row(&self, key: &TagKey, query: &Query) -> Option<BarEntry> {
        let (map, datum) = self.maps.iter().find(|(map, _)| query.includes(map, &self.group))?;
        let action = match datum {
            Some(tag) => Action::Disc(DiscAction::Open { map: map.clone(), tag: *tag, field: None }),
            None => Action::OpenAsset { asset: assets::tag_id(key), map: (!map.is_empty()).then(|| map.clone()) },
        };
        let group = &self.group;
        Some(BarEntry::new(
            format!("tag:{map}:{group}:{}", key.path), "tag", &self.name,
            format!("{group} · {} · {map}", key.path), BarTarget::Action(action),
        ))
    }
}

#[derive(Default)]
pub(super) struct Library {
    tags: Vec<(TagKey, Tag)>,
    names: Index,
    pub(super) assets: Rows,
    pub(super) warnings: Vec<String>,
    // Only the few entries with a recency boost change between visits.
    by_key: BTreeMap<TagKey, usize>,
    promoted: Vec<usize>,
    shown: String,
}

impl Library {
    pub(super) fn read(input: LibraryInput, shown: String) -> Self {
        let LibraryInput { roots, maps, registry } = input;
        let set = assets::read_set(&roots.data);
        let mut library = Self { shown, ..Self::default() };
        let mut tags = BTreeMap::new();
        for (key, tree) in QuickTags::read(&roots.tree, &set).0 {
            let mut maps: Vec<_> = tree.maps.into_iter().map(|name| (name, None)).collect();
            if maps.is_empty() { maps.push((String::new(), None)); }
            tags.insert(key, Tag { name: tree.name, group: tree.group, maps });
        }
        for (map, input) in maps {
            let disc = match disc_search::command_rows(input, &map, registry) {
                Ok(rows) => rows,
                Err(why) => {
                    library.warnings.push(format!("Could not read {map}: {why}"));
                    continue;
                }
            };
            for row in disc {
                let Some(group) = tags::defs::parse_fourcc(&format!("{:4}", row.group)) else { continue };
                let tag = tags.entry(TagKey::new(group, &row.path)).or_insert_with(|| Tag {
                    name: row.name, group: row.group, maps: Vec::new(),
                });
                if !tag.maps.iter().any(|(m, _)| m.eq_ignore_ascii_case(&map)) {
                    tag.maps.push((row.map, Some(map::TagId(row.tag))));
                }
            }
        }
        for (key, mut tag) in tags {
            tag.maps.sort_by_key(|(map, _)| !map.eq_ignore_ascii_case(&library.shown));
            let current = tag.maps[0].0.eq_ignore_ascii_case(&library.shown) && !library.shown.is_empty();
            let class = super::super::quick_open::standing(&tag.group);
            // The common name is an alias of the weapon, never of its
            // textures, sound files or a neighbouring folder.
            let alias = if tag.group == "weap" && tag.name.eq_ignore_ascii_case("rocket_launcher") { " bazooka" } else { "" };
            library.names.push(&tag.name, &format!("{} {}{alias}", key.path, tag.group), Bias { current, class, recent: 0 });
            library.by_key.insert(key.clone(), library.tags.len());
            library.tags.push((key, tag));
        }
        let mut palette = Palette::default();
        package_assets(&roots.tree, "", &set, usize::MAX, usize::MAX, &mut palette);
        for entry in palette.entries {
            if let Action::OpenAsset { asset, .. } = entry.action {
                let label = asset_label(&entry.label);
                library.assets.push(BarEntry::new(asset.clone(), entry.kind.name(), label, entry.detail,
                    method("shell.open", json!({"asset":asset}))), Bias::default());
            }
        }
        for project in ::workspace::project::list(&roots) {
            let Some(name) = project.level.as_deref().or(project.name.as_deref()) else { continue };
            library.assets.push(BarEntry::new(format!("project:{name}"), "project", name, project.path,
                method("doc.open", json!({"project":name}))), Bias::default());
        }
        library
    }

    pub(super) fn recent(&mut self, recent: &[String]) {
        for row in self.promoted.drain(..) {
            self.names.bias_mut(row).recent = 0;
            self.tags[row].1.maps.sort_by(|(a, _), (b, _)| {
                (!a.eq_ignore_ascii_case(&self.shown), a).cmp(&(!b.eq_ignore_ascii_case(&self.shown), b))
            });
        }
        for (i, id) in recent.iter().enumerate() {
            let Some((map, rest)) = id.strip_prefix("tag:").and_then(|id| id.split_once(':')) else { continue };
            let Some((group, path)) = rest.split_once(':') else { continue };
            let Some(code) = tags::defs::parse_fourcc(&format!("{group:4}")) else { continue };
            let Some(&row) = self.by_key.get(&TagKey::new(code, path)) else { continue };
            let copies = &mut self.tags[row].1.maps;
            if self.names.bias_mut(row).recent == 0
                && let Some(at) = copies.iter().position(|(m, _)| m.eq_ignore_ascii_case(map))
            {
                copies[..=at].rotate_right(1);
                self.names.bias_mut(row).recent = boost(i);
                self.promoted.push(row);
            }
        }
        self.assets.recent(recent);
    }

    pub(super) fn search(&self, text: &str, only: Option<&BTreeSet<TagKey>>, limit: usize, out: &mut Vec<(Rank, BarEntry)>) {
        let query = Query::parse(text, false);
        let words = query.terms().join(" ");
        let filter = |i: usize| {
            let (key, tag) = &self.tags[i];
            only.is_none_or(|keys| keys.contains(key)) && tag.maps.iter().any(|(map, _)| query.includes(map, &tag.group))
        };
        let filtered = only.is_some() || text.contains(':');
        for hit in self.names.search(&words, limit, if filtered { Some(&filter) } else { None }) {
            let (key, tag) = &self.tags[hit.row];
            if let Some(row) = tag.row(key, &query) {
                out.push((hit.rank, row));
            }
        }
    }
}

/// Package items often have the storage name "tags/name.group.yaml".
fn asset_label(label: &str) -> &str {
    let leaf = label.rsplit(['/', '\\']).next().unwrap_or(label);
    match leaf.strip_suffix(".yaml").or_else(|| leaf.strip_suffix(".yml")) {
        Some(file) => file.rsplit_once('.').map_or(file, |(stem, _)| stem),
        None => leaf,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_labels_leave_storage_names_out() {
        assert_eq!(asset_label("tags/threshold_clouds.sky.yaml"), "threshold_clouds");
        assert_eq!(asset_label("a.b"), "a.b");
    }
}
