//! An on-demand extension of the Library index. Opening a level and
//! reading the normal index do no reference-path work. Only a link picker
//! or tag.choices requests a scan, for peers of the source tag's group.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use map::{FourCC, TagId};
use tag_links::{FieldUses, Link};
use tags::repo::{TagKey, TagRepo, Value, format};

use super::{App, Index, LinkPeers};

type Job = Arc<OnceLock<Result<FieldUses, String>>>;

#[derive(Default)]
pub(super) struct Requests {
    jobs: BTreeMap<FourCC, Job>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn request_link_peers(&mut self, source: TagId) {
        let Some(group) = self.shown_tags().tag(source).map(|tag| tag.group) else {
            return;
        };
        let Ok(index) = self.index() else { return };
        let requests = &mut self.graph.field_links;
        if requests.jobs.contains_key(&group)
            || requests.jobs.values().filter(|job| job.get().is_none()).count() >= 2
        {
            return;
        }
        let Some(root) = self.graph.root.clone() else { return };
        let job = Arc::new(OnceLock::new());
        requests.jobs.insert(group, job.clone());
        std::thread::spawn(move || {
            let links = scan(&index, &root, group, || Arc::strong_count(&job) > 1);
            let _ = job.set(links);
        });
    }

    pub(crate) fn likely_links(&self, source: TagId, path: &str) -> LinkPeers {
        let doc = self.shown_tags();
        let Some(tag) = doc.tag(source) else {
            return LinkPeers::Unavailable("The field's tag is no longer open".into());
        };
        if let Some(why) = self.index_error() {
            return LinkPeers::Unavailable(format!("The Library index could not be read: {why}"));
        }
        if self.graph.root.is_none() {
            return LinkPeers::Unavailable("The Library has no extracted tags".into());
        }
        let (Some(index), Some(links)) = (
            self.graph.index.as_ref(),
            self.graph.field_links.jobs.get(&tag.group).and_then(|job| job.get()),
        ) else {
            return LinkPeers::Reading;
        };
        let links = match links {
            Ok(links) => links,
            Err(why) => return LinkPeers::Unavailable(why.clone()),
        };
        let Some(path) = crate::app::tag_api::reference_path(doc, source, path) else {
            return LinkPeers::Unavailable("This field has no reference path".into());
        };
        let key = TagKey::new(tag.group, &tag.name);
        let likely = links.likely(&path, index.key_id(&key)).into_iter()
            .map(|(key, count)| (index.names.keys[key as usize].clone(), count))
            .collect();
        LinkPeers::Ready(likely)
    }
}

fn scan(index: &Index, root: &Path, group: FourCC, wanted: impl Fn() -> bool) -> Result<FieldUses, String> {
    let store = TagRepo::open(root).map_err(|why| why.to_string())?;
    let keys = &index.names.keys;
    let first = keys.partition_point(|key| key.group < group) as u32;
    let mut fields = FieldUses::default();
    let mut path = Vec::new();
    for (&(source, variant), edges) in index.files.range((first, None)..) {
        let key = &keys[source as usize];
        if key.group != group {
            break;
        }
        if !wanted() {
            return Err("The Library changed".into());
        }
        if edges.uses.is_empty() {
            continue;
        }
        let variant = variant.map(|v| index.names.variants[v as usize].as_str());
        let file = store.path_of(key, variant);
        let bytes = std::fs::read(file).map_err(|why| format!("Could not read {key}: {why}"))?;
        let tag = format::decode(&bytes).map_err(|why| format!("Could not read {key}: {why}"))?;
        let Some(tree) = tag.tree() else { continue };
        path.clear();
        path.push(u32::from(tree.format.code()));
        tag_links::walk(
            |i| tree.nodes.get(i as usize).map(|n| (n.size, n.fields.as_slice())),
            |v| match v {
                Value::Block(i) => Some(Link::Block(*i)),
                Value::Ref(key) => Some(Link::Reference(key)),
                _ => None,
            },
            |offsets, key| {
                if let Some(target) = index.key_id(key) {
                    path.truncate(1);
                    path.extend_from_slice(offsets);
                    fields.record(&path, source, target);
                }
            },
        );
    }
    fields.seal();
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::graph::{build, tests::{Temp, key, tree}};

    #[test]
    fn links_scan_one_group_and_preserve_distinct_fields() {
        let temp = Temp::new("index-field-links");
        let root = temp.path("tags");
        tree(&root);
        let index = build(&root, &|_, _| {}).unwrap();
        let links = scan(&index, &root, FourCC(*b"scnr"), || true).unwrap();
        let alpha = index.key_id(&key(b"scnr", "scenarios\\alpha")).unwrap();
        let pixels = index.key_id(&key(b"bitm", "objects\\pixels")).unwrap();
        let rifle = index.key_id(&key(b"weap", "objects\\weapons\\rifle")).unwrap();
        let mut first = vec![(pixels, 1), (rifle, 1)];
        first.sort_unstable();
        assert_eq!(links.likely(&[0, 4], Some(alpha)), first);
        assert_eq!(links.likely(&[0, 8], Some(alpha)), [(pixels, 1)]);
        assert!(links.likely(&[1, 4], None).is_empty());
    }
}
