//! The project build's incremental cache (docs/tools/workspace/tag-workspace.md,
//! "Build speed"), one directory per project beside the tree's other
//! workspace data: `<data>/workspace/build/<project>/`. `workspace.status`
//! counts its bytes under `sizes.projects` and `workspace.prune` removes a
//! project's directory unused for a week.
//!
//! | File | Holds |
//! |---|---|
//! | [`INDEX_FILE`] | the layout hash of each group the entries use, one [`Entry`] per tag the last build read, and the last output's [`Kept`] |
//! | [`OUTPUT_FILE`] | the last output's bytes |
//! | [`TREES_DIR`]`/<sha>.laid` | a tag's laid tree ([`tag_repo_build::Laid`]), by the SHA-256 of the tag's file form |
//!
//! An entry is keyed by its tag's inputs ([`input_of`]): the [`loose_hash`]
//! of the tag as the build takes it (its loose file with its edits
//! applied), its group's extraction layout hash and the kits' identity. A
//! build notes every tag it reads ([`BuildCache::note`]): an entry whose
//! input is unchanged is reused, any other is rebuilt and listed in
//! [`Report::changed`]. A group whose layout hash moved since the last
//! build drops its entries before the build starts ([`Report::dropped`]).
//!
//! A fresh build lays out only the tags the cache holds no laid tree for
//! ([`BuildCache::laid`], [`tag_repo_build::to_tag_set_reusing`]) and keeps the
//! trees it laid ([`BuildCache::keep_laid`]). A tree is reused only for
//! the exact file form ([`tags::repo::format::encode`]) it was laid from,
//! so it stands for the tag whatever kits or edits made it; the trees of
//! dropped entries go when the index is saved.
//!
//! The output is reused whole when its key ([`BuildCache::output`]) is the
//! last build's: the build's own key ([`crate::project_build::Receipt::key`])
//! with the tree's extraction record of the base map and each import
//! layer's manifest and record. A tree without an extraction record never
//! reuses its output: nothing would name a re-extracted tag. Kits do not
//! run on a reused output, so a kit's output must follow from its
//! fingerprint and the stack.
//!
//! The layout hash of a group is the one the tree's extraction record
//! gives for the base map, or the builtin schema's
//! (`tag_repo_build::extract::Layouts`) for a group the record lacks (one only
//! an authored or import layer has).
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use map::FourCC;
use serde::{Deserialize, Serialize};
use tags::repo::store::group_ext;
use tags::repo::{LooseTag, TagKey, TagRepo};
use tag_repo_build::Laid;

use crate::edits::{key_text, loose_hash};
use crate::project::{LayerInfo, ProjectError, Roots};

/// Raised when an entry or an output of the same inputs would differ.
pub const CACHE_VERSION: u32 = 2;
/// The caches' directory under `<data>/workspace/`.
pub const BUILD_DIR: &str = "build";
/// The index in a project's cache.
pub const INDEX_FILE: &str = "cache.json";
/// The last output in a project's cache.
pub const OUTPUT_FILE: &str = "last.map";
/// The laid trees in a project's cache.
pub const TREES_DIR: &str = "trees";

fn invalid(why: impl Into<String>) -> ProjectError {
    ProjectError::Invalid(why.into())
}

/// One tag's entry: its group (file-name form), its input hash and, when
/// the cache holds its laid tree, the SHA-256 of the file form it was laid
/// from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub group: String,
    pub input: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub laid: String,
}

/// A kit as a kept output's receipt lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptKit {
    pub name: String,
    pub fingerprint: String,
    pub added: Vec<String>,
    pub notes: Vec<String>,
}

/// What the receipt of the last output took from the build's work, so a
/// reused output gives the same receipt.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// The output key ([`BuildCache::output`]).
    pub key: String,
    /// SHA-256 of [`OUTPUT_FILE`].
    pub sha: String,
    pub kits: Vec<KeptKit>,
    pub closure: usize,
    pub rebuilt: Vec<String>,
    pub added: Vec<String>,
    pub memory_size: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Index {
    version: u32,
    /// Group (file-name form) to its layout hash.
    layouts: BTreeMap<String, String>,
    /// `<group>:<path>` to its entry.
    entries: BTreeMap<String, Entry>,
    output: Option<Kept>,
}

/// What the cache did for one build.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Entries whose input was unchanged.
    pub reused: usize,
    /// Entries made or remade.
    pub rebuilt: usize,
    /// Entries dropped before the build: their group's layout hash moved,
    /// or the cache was of another [`CACHE_VERSION`].
    pub dropped: usize,
    /// The tags rebuilt, `<group>:<path>`.
    pub changed: Vec<String>,
    /// Trees the build laid out ([`BuildCache::keep_laid`]).
    pub laid_out: usize,
    /// Laid trees the build took from the cache ([`BuildCache::laid`]).
    pub laid_reused: usize,
    /// The last output was the answer: nothing was rebuilt or laid out.
    pub output_reused: bool,
}

/// A project's cache, open for one build.
pub struct BuildCache {
    dir: PathBuf,
    index: Index,
    /// The layout hash of each group, as known for this build.
    layouts: BTreeMap<String, String>,
    kits: String,
    /// What the output key adds to the build key; `None` when the output
    /// is never reused.
    inputs: Option<String>,
    seen: BTreeSet<String>,
    /// `<group>:<path>` to the SHA-256 of the tag's file form, for the
    /// tags [`BuildCache::laid`] was given.
    forms: HashMap<String, String>,
    report: Report,
}

/// `project`'s cache directory.
pub fn dir_of(roots: &Roots, project: &str) -> PathBuf {
    roots.workspace().join(BUILD_DIR).join(project)
}

/// The kits' identity: each name and fingerprint, in order.
pub fn kits_identity<'a>(kits: impl IntoIterator<Item = (&'a str, String)>) -> String {
    let mut h = content_hash::Hasher::default();
    for (name, fingerprint) in kits {
        for part in [name.as_bytes(), fingerprint.as_bytes()] {
            h.update(&(part.len() as u64).to_le_bytes());
            h.update(part);
        }
    }
    h.finish().to_string()
}

/// An entry's input: the tag as the build takes it, its group's layout
/// hash and the kits' identity.
pub fn input_of(tag: &LooseTag, layout: &str, kits: &str) -> String {
    let mut h = content_hash::Hasher::default();
    let loose = loose_hash(tag).to_string();
    let key = key_text(&tag.key);
    for part in [
        &CACHE_VERSION.to_le_bytes()[..],
        key.as_bytes(),
        loose.as_bytes(),
        layout.as_bytes(),
        kits.as_bytes(),
    ] {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finish().to_string()
}

/// The layout hash of each group the tree's extraction record gives for
/// map `base`, and the record's text for the output key (`None` without
/// a record or without `base` in it).
pub fn record_of(
    tree: &TagRepo,
    base: &str,
) -> Result<(BTreeMap<String, String>, Option<String>), ProjectError> {
    let Some(r) = tree.extract_record()? else {
        return Ok((BTreeMap::new(), None));
    };
    let Some(m) = r.maps.get(base) else {
        return Ok((BTreeMap::new(), None));
    };
    let mut text = format!(
        "extractor {}\nformat {}\nfile {}\n",
        r.extractor, r.format, m.file
    );
    let mut layouts = BTreeMap::new();
    for (g, rec) in &m.groups {
        let g = group_ext(*g);
        text.push_str(&format!("{g} {}\n", rec.layout));
        layouts.insert(g, rec.layout.clone());
    }
    Ok((layouts, Some(text)))
}

/// A group from its file-name form ([`group_ext`]).
fn parse_group(s: &str) -> Option<FourCC> {
    match s.len() {
        4 => Some(FourCC(s.as_bytes().try_into().ok()?)),
        8 => u32::from_str_radix(s, 16).ok().map(FourCC::from_u32),
        _ => None,
    }
}

impl BuildCache {
    /// The cache of `project` for a build over the tree `tree` (opened at
    /// the tree's root) with base map `base`, the stack's `layers` and the
    /// kits' identity.
    pub fn for_build(
        roots: &Roots,
        project: &str,
        tree: &TagRepo,
        base: &str,
        layers: &[LayerInfo],
        kits: String,
    ) -> Result<Self, ProjectError> {
        let (layouts, record) = record_of(tree, base)?;
        let inputs = match record {
            None => None,
            Some(mut text) => {
                for l in layers.iter().filter(|l| l.kind == "import") {
                    let repo = TagRepo::open(&l.path)?;
                    text.push_str(&format!("import {}\n", l.name));
                    if repo.has_manifest(&l.name) {
                        text.push_str(&repo.manifest(&l.name)?.to_text());
                    }
                    if let Some(r) = repo.extract_record()? {
                        text.push_str(&r.to_text());
                    }
                }
                Some(text)
            }
        };
        Ok(Self::open(dir_of(roots, project), layouts, kits, inputs))
    }

    /// The cache in `dir`, with the layout hashes known for this build
    /// (others come from the builtin schema), the kits' identity, and what
    /// the output key adds to the build key (`None`: never reuse the
    /// output). Entries of a group whose layout hash moved are dropped; a
    /// missing or unreadable index is an empty cache.
    pub fn open(
        dir: PathBuf,
        layouts: BTreeMap<String, String>,
        kits: String,
        inputs: Option<String>,
    ) -> Self {
        let read = std::fs::read(dir.join(INDEX_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<Index>(&b).ok());
        let mut report = Report::default();
        let index = match read {
            Some(i) if i.version == CACHE_VERSION => i,
            Some(i) => {
                report.dropped = i.entries.len();
                Index::default()
            }
            None => Index::default(),
        };
        let mut cache = BuildCache {
            dir,
            index,
            layouts,
            kits,
            inputs,
            seen: BTreeSet::new(),
            forms: HashMap::new(),
            report,
        };
        let old: Vec<(String, String)> = cache
            .index
            .layouts
            .iter()
            .map(|(g, h)| (g.clone(), h.clone()))
            .collect();
        let mut moved = BTreeSet::new();
        for (g, was) in old {
            let now = match parse_group(&g) {
                Some(group) => cache.layout(group),
                None => String::new(),
            };
            if now != was {
                moved.insert(g);
            }
        }
        if !moved.is_empty() {
            let before = cache.index.entries.len();
            cache.index.entries.retain(|_, e| !moved.contains(&e.group));
            cache.report.dropped += before - cache.index.entries.len();
            cache.index.output = None;
        }
        cache
    }

    /// The layout hash of `group` for this build.
    fn layout(&mut self, group: FourCC) -> String {
        let g = group_ext(group);
        if let Some(h) = self.layouts.get(&g) {
            return h.clone();
        }
        let h = tag_repo_build::extract::Layouts::new(tags::schema::Schema::builtin()).hash(group);
        self.layouts.insert(g, h.clone());
        h
    }

    /// The tag the build read, as it takes it: its entry reused or
    /// rebuilt. A tag noted twice counts once.
    pub fn note(&mut self, tag: &LooseTag) {
        let key = key_text(&tag.key);
        if !self.seen.insert(key.clone()) {
            return;
        }
        let layout = self.layout(tag.key.group);
        let input = input_of(tag, &layout, &self.kits);
        if self
            .index
            .entries
            .get(&key)
            .is_some_and(|e| e.input == input)
        {
            self.report.reused += 1;
            return;
        }
        self.report.rebuilt += 1;
        self.report.changed.push(key.clone());
        // A laid tree stands for its file form, not the entry's input.
        let laid = self
            .index
            .entries
            .get(&key)
            .map(|e| e.laid.clone())
            .unwrap_or_default();
        self.index.entries.insert(
            key,
            Entry {
                group: group_ext(tag.key.group),
                input,
                laid,
            },
        );
    }

    /// The laid trees the cache holds for `tags` (noted, as the build
    /// takes them), by key: a tag's tree only when the cache's was laid
    /// from the tag's file form as it is now. A tree file that is missing
    /// or does not read is a miss.
    pub fn laid(&mut self, tags: &[LooseTag]) -> HashMap<TagKey, Laid> {
        let mut out = HashMap::new();
        for t in tags.iter().filter(|t| t.tree().is_some()) {
            let key = key_text(&t.key);
            let form = form_of(t);
            let held = self.index.entries.get(&key).is_some_and(|e| e.laid == form);
            if held
                && let Ok(bytes) = std::fs::read(self.tree_path(&form))
                && let Ok(laid) = Laid::decode(&bytes)
            {
                out.insert(t.key.clone(), laid);
                self.report.laid_reused += 1;
            }
            self.forms.insert(key, form);
        }
        out
    }

    /// Keep the trees the build laid out, each for the file form
    /// [`BuildCache::laid`] saw of its tag; a tree of a tag it was not
    /// given, or of one the build did not note, is not kept.
    pub fn keep_laid(&mut self, fresh: &[(TagKey, Laid)]) -> Result<(), ProjectError> {
        self.report.laid_out += fresh.len();
        for (k, laid) in fresh {
            let key = key_text(k);
            let Some(form) = self.forms.get(&key).cloned() else {
                continue;
            };
            let path = self.tree_path(&form);
            let Some(entry) = self.index.entries.get_mut(&key) else {
                continue;
            };
            write_atomic(&path, &laid.encode())?;
            entry.laid = form;
        }
        Ok(())
    }

    fn tree_path(&self, form: &str) -> PathBuf {
        self.dir.join(TREES_DIR).join(format!("{form}.laid"))
    }

    /// The output key for the build key `key`; `None` when the output is
    /// never reused.
    fn output_key(&self, key: &str) -> Option<String> {
        let inputs = self.inputs.as_ref()?;
        let mut h = content_hash::Hasher::default();
        for part in [
            &CACHE_VERSION.to_le_bytes()[..],
            key.as_bytes(),
            inputs.as_bytes(),
        ] {
            h.update(&(part.len() as u64).to_le_bytes());
            h.update(part);
        }
        Some(h.finish().to_string())
    }

    /// The last output and what its receipt kept, when the build key `key`
    /// and the tree's inputs are the last build's and its bytes are whole.
    pub fn output(&mut self, key: &str) -> Option<(Kept, Vec<u8>)> {
        let want = self.output_key(key)?;
        let kept = self.index.output.clone().filter(|k| k.key == want)?;
        let bytes = std::fs::read(self.dir.join(OUTPUT_FILE)).ok()?;
        if content_hash::Sha256::of(&bytes).to_string() != kept.sha {
            return None;
        }
        self.report.output_reused = true;
        self.report.reused = self.index.entries.len();
        Some((kept, bytes))
    }

    /// Keep `bytes` as the output of the build key `key`, with what its
    /// receipt took from the build ([`Kept::key`] and [`Kept::sha`] are
    /// set here). Nothing is kept when the output is never reused.
    pub fn keep_output(
        &mut self,
        key: &str,
        mut kept: Kept,
        bytes: &[u8],
    ) -> Result<(), ProjectError> {
        let Some(want) = self.output_key(key) else {
            self.index.output = None;
            return Ok(());
        };
        kept.key = want;
        kept.sha = content_hash::Sha256::of(bytes).to_string();
        write_atomic(&self.dir.join(OUTPUT_FILE), bytes)?;
        self.index.output = Some(kept);
        Ok(())
    }

    /// Write the index and give the report. A build that read tags keeps
    /// the entries of those tags only; one that reused its output keeps
    /// them all.
    pub fn save(mut self) -> Result<Report, ProjectError> {
        if !self.report.output_reused {
            let seen = &self.seen;
            self.index.entries.retain(|k, _| seen.contains(k));
        }
        self.prune_trees();
        let used: BTreeSet<&String> = self.index.entries.values().map(|e| &e.group).collect();
        self.index.layouts = self
            .layouts
            .iter()
            .filter(|(g, _)| used.contains(g))
            .map(|(g, h)| (g.clone(), h.clone()))
            .collect();
        self.index.version = CACHE_VERSION;
        let text = serde_json::to_vec_pretty(&self.index)
            .map_err(|e| invalid(format!("the build cache's index: {e}")))?;
        write_atomic(&self.dir.join(INDEX_FILE), &text)?;
        Ok(self.report)
    }
}

impl BuildCache {
    /// Remove the tree files no entry names (their entries were dropped or
    /// remade from another file form) and any half-written one.
    fn prune_trees(&self) {
        let Ok(dir) = std::fs::read_dir(self.dir.join(TREES_DIR)) else {
            return;
        };
        let named: BTreeSet<String> = self
            .index
            .entries
            .values()
            .filter(|e| !e.laid.is_empty())
            .map(|e| format!("{}.laid", e.laid))
            .collect();
        for f in dir.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if !named.contains(&name) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

/// SHA-256 of `tag`'s file form: what its laid tree follows from.
fn form_of(tag: &LooseTag) -> String {
    content_hash::Sha256::of(&tags::repo::format::encode(tag)).to_string()
}

/// `bytes` to `path` through a hidden sibling, so a reader never sees half
/// a file.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ProjectError> {
    let fail = |e: std::io::Error| invalid(format!("the build cache {}: {e}", path.display()));
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(fail)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.tmp{}", timeline::process_id()));
    std::fs::write(&tmp, bytes).map_err(fail)?;
    std::fs::rename(&tmp, path).map_err(fail)
}
