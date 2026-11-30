//! Our setting pages as tags in the main menu map: a `sily` per setting
//! and a `goof` page per file of `content/ui/settings/`
//! (docs/extensions/game/adding-ui.md, "Add a setting row").
//!
//! A file names a page and its settings:
//!
//! ```yaml
//! page: more-options
//! page_id: 4096
//! settings:
//!   - key: gravity
//!     number: 4096
//!     feed: ext.gravity
//!     title: Gravity
//!     help: Gravity for everyone, as a share of the game's.
//!     default: 100
//!     options:
//!       - { value: 50, label: "50%" }
//!       - { value: 100, label: "100%" }
//! ```
//!
//! The retail editor lists a page's settings by their `sily` tags and
//! reads and writes each value through the setter (`0x2373be`) and its
//! getter. Our numbers start at [`FIRST_NUMBER`], past the record's own,
//! and the feed ([`crate::setting_feed`]) answers them. A `sily` names its
//! title, help and labels as string ids by name ([`string_name`]); the
//! same plan lists the text each name stands for ([`texts`]), which the
//! string feed serves.
//!
//! The `goof` is rewritten as a block tree with its pages block grown (old
//! pages first, so retail's are found as before); its other blocks keep
//! their addresses in the pinned image, so the tag is kept as a template
//! ([`Injection::templates`]).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use anyhow::{Context, Result, bail};
use map::build::{Block, TagPayload, TagSet};
use map::{FourCC, Map, TagId};
use serde::{Deserialize, Serialize};
use tags::ui::{self, MapSource, Source};

/// Where the files are, from the checkout's root.
pub const DIR: &str = "content/ui/settings";
/// The first setting number and page id of ours: past the record's
/// settings (`variants::record::all_settings`) and retail's pages.
pub const FIRST_NUMBER: u32 = 0x1000;
/// Where our `sily` tags are named.
pub const TAG_DIR: &str = "multiplayer\\game_variant_settings\\h2recomp\\";

const SILY: FourCC = FourCC(*b"sily");
const GOOF_SIZE: u32 = 0x170;
const GOOF_PAGES: usize = 0x18;
const GOOF_UNIC: usize = 0x20;
const PAGE_SIZE: usize = 0x18;
const PAGE_SETTINGS: usize = 0x08;
const SILY_SIZE: usize = 0x24;
const SILY_UNIC: u32 = 0x08;
const SILY_TITLE: u32 = 0x10;
const SILY_CAPITALS: u32 = 0x14;
const SILY_HELP: u32 = 0x18;
const SILY_OPTIONS: u32 = 0x1c;
const OPTION_SIZE: usize = 0x0c;
const OPTION_LABEL: usize = 0x08;

/// One file of `content/ui/settings/`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsDoc {
    pub page: String,
    /// The `goof` page's id, what `0x236a3a` looks the page up by.
    pub page_id: u32,
    pub settings: Vec<SettingDoc>,
    /// Rows that vary at run time (a script's options): a repeat over a
    /// list the feed answers ([`ListDoc`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lists: Vec<ListDoc>,
}

/// A list data point: `max` setting slots numbered from `number`, one per
/// row of the list `source` names (`script_options`; see
/// [`crate::setting_feed::lists`]). The page has every slot as a `sily` of
/// `choices` options (the values `0..choices`, the index of the row's
/// choice); the feed fills each slot's title, help and choice labels with
/// the row the list has for the record, and a slot past the list's length
/// has no row. The slot's feed is `list.<source>.<slot>`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ListDoc {
    pub key: String,
    /// The first slot's setting number.
    pub number: u32,
    pub source: String,
    pub max: u32,
    pub choices: u32,
    /// What a slot shows when the list does not name it.
    pub title: String,
}

/// The most slots a list has and the most choices a slot has.
pub const MAX_LIST_SLOTS: u32 = 64;
pub const MAX_LIST_CHOICES: u32 = 16;

impl ListDoc {
    /// The slots as settings.
    fn slots(&self) -> Vec<SettingDoc> {
        (0..self.max)
            .map(|i| SettingDoc {
                key: format!("{}{i}", self.key),
                number: self.number + i,
                feed: format!("list.{}.{i}", self.source),
                title: self.title.clone(),
                help: String::new(),
                default: 0,
                options: (0..self.choices as i32)
                    .map(|v| OptionDoc {
                        value: v,
                        label: v.to_string(),
                    })
                    .collect(),
            })
            .collect()
    }

    fn check(&self) -> Result<(), String> {
        if !ident(&self.key) || !ident(&self.source) {
            return Err(format!("list {:?}: key and source are letters, digits, '-' and '_'", self.key));
        }
        if self.number < FIRST_NUMBER {
            return Err(format!("list {}: number {} is under {FIRST_NUMBER}", self.key, self.number));
        }
        if !(1..=MAX_LIST_SLOTS).contains(&self.max) {
            return Err(format!("list {}: max is 1 to {MAX_LIST_SLOTS}", self.key));
        }
        if !(2..=MAX_LIST_CHOICES).contains(&self.choices) {
            return Err(format!("list {}: choices is 2 to {MAX_LIST_CHOICES}", self.key));
        }
        Ok(())
    }
}

/// One setting: a `sily`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SettingDoc {
    pub key: String,
    pub number: u32,
    /// The feed's name for the value ([`crate::setting_feed::Feed`]).
    pub feed: String,
    pub title: String,
    #[serde(default)]
    pub help: String,
    pub default: i32,
    pub options: Vec<OptionDoc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OptionDoc {
    pub value: i32,
    pub label: String,
}

/// Which text of a setting a string name stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextName {
    Title,
    Help,
    Label(usize),
}

impl SettingsDoc {
    /// The file's text.
    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    pub fn parse(name: &str, text: &str) -> Result<Self, String> {
        let doc: Self = serde_yaml_ng::from_str(text).map_err(|e| format!("{name}.yaml: {e}"))?;
        if doc.page != name {
            return Err(format!(
                "{name}.yaml: page {:?} is not the file's name",
                doc.page
            ));
        }
        doc.check().map_err(|e| format!("{name}.yaml: {e}"))?;
        Ok(doc)
    }

    /// Every setting of the page: the written ones, then each list's slots.
    pub fn rows(&self) -> Vec<SettingDoc> {
        let mut rows = self.settings.clone();
        for l in &self.lists {
            rows.extend(l.slots());
        }
        rows
    }

    fn check(&self) -> Result<(), String> {
        for l in &self.lists {
            l.check()?;
        }
        if !ident(&self.page) {
            return Err(format!("page {:?}: letters, digits, '-' and '_'", self.page));
        }
        if self.page_id < FIRST_NUMBER {
            return Err(format!(
                "page_id {} is under {FIRST_NUMBER}, the first of ours",
                self.page_id
            ));
        }
        let mut keys = BTreeSet::new();
        let mut numbers = BTreeSet::new();
        for s in &self.rows() {
            if !ident(&s.key) {
                return Err(format!("key {:?}: letters, digits, '-' and '_'", s.key));
            }
            if !keys.insert(&s.key) {
                return Err(format!("key {:?} is on the page twice", s.key));
            }
            if s.number < FIRST_NUMBER {
                return Err(format!(
                    "{}: number {} is under {FIRST_NUMBER}, the first of ours",
                    s.key, s.number
                ));
            }
            if !numbers.insert(s.number) {
                return Err(format!("{}: number {} is on the page twice", s.key, s.number));
            }
            if s.options.is_empty() {
                return Err(format!("{}: no options", s.key));
            }
            if !s.options.iter().any(|o| o.value == s.default) {
                return Err(format!("{}: default {} is not an option", s.key, s.default));
            }
            let mut values = BTreeSet::new();
            if let Some(o) = s.options.iter().find(|o| !values.insert(o.value)) {
                return Err(format!("{}: value {} is offered twice", s.key, o.value));
            }
        }
        Ok(())
    }
}

fn ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Every doc of a package item together: a page id or a setting number
/// taken twice is a named error.
pub fn check_all(docs: &[SettingsDoc]) -> Result<(), String> {
    let mut pages = BTreeSet::new();
    let mut numbers = BTreeMap::new();
    for d in docs {
        if !pages.insert(d.page_id) {
            return Err(format!("{}: page_id {} is another page's", d.page, d.page_id));
        }
        for s in &d.rows() {
            if let Some(other) = numbers.insert(s.number, &d.page) {
                return Err(format!(
                    "{}: number {} is already {other}'s",
                    d.page, s.number
                ));
            }
        }
    }
    Ok(())
}

/// The name of a setting's `sily` tag.
pub fn tag_name(page: &str, key: &str) -> String {
    format!("{TAG_DIR}{page}\\{key}")
}

/// The string id name of one text of a setting (`h2r_`, the page, the key
/// and which text).
pub fn string_name(page: &str, key: &str, text: TextName) -> String {
    let which = match text {
        TextName::Title => "title".to_owned(),
        TextName::Help => "help".to_owned(),
        TextName::Label(i) => format!("label{i}"),
    };
    format!("h2r_{page}_{key}_{which}").replace('-', "_")
}

/// Every text the `sily` tags name, by string name: what the string feed
/// serves.
pub fn texts(docs: &[SettingsDoc]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for d in docs {
        for s in &d.rows() {
            out.insert(string_name(&d.page, &s.key, TextName::Title), s.title.clone());
            out.insert(string_name(&d.page, &s.key, TextName::Help), s.help.clone());
            for (i, o) in s.options.iter().enumerate() {
                out.insert(
                    string_name(&d.page, &s.key, TextName::Label(i)),
                    o.label.clone(),
                );
            }
        }
    }
    out
}

/// The `sily` for `s`, its strings resolved in `unic`.
pub fn sily_block(page: &str, s: &SettingDoc, unic: TagId) -> Block {
    let mut b = Block::zeroed(SILY_SIZE);
    b.put_u32(0, s.number);
    b.tag_ref(SILY_UNIC, unic);
    b.string_id(SILY_TITLE, &string_name(page, &s.key, TextName::Title));
    b.string_id(
        SILY_CAPITALS,
        &string_name(page, &s.key, TextName::Title).to_uppercase(),
    );
    b.string_id(SILY_HELP, &string_name(page, &s.key, TextName::Help));
    let mut options = Block::zeroed(OPTION_SIZE * s.options.len());
    for (i, o) in s.options.iter().enumerate() {
        let at = OPTION_SIZE * i;
        options.put_u32(at, u32::from(o.value == s.default));
        options.put_u32(at + 4, o.value as u32);
        options.string_id(
            (at + OPTION_LABEL) as u32,
            &string_name(page, &s.key, TextName::Label(i)),
        );
    }
    b.block(SILY_OPTIONS, s.options.len() as u32, options);
    b
}

/// What the map's `goof` says that the pages are made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub goof: TagId,
    /// The root as it is (`0x170` bytes).
    pub root: Vec<u8>,
    /// The pages block's entries as they are.
    pub pages: Vec<u8>,
    /// The `unic` the pages' strings resolve in.
    pub unic: TagId,
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Reads the map's one `goof`.
pub fn read_facts<R: Read + Seek>(map: &mut Map<R>) -> Result<Facts> {
    let mut src = MapSource::new(map);
    let goofs: Vec<TagId> = src
        .map_ref()
        .tags()
        .iter()
        .filter(|t| t.group == ui::VARIANT_SETTINGS)
        .map(|t| t.id)
        .collect();
    let [goof] = goofs.as_slice() else {
        bail!("the map has {} goof tags, expected 1", goofs.len());
    };
    let at = src.address(*goof).context("the goof has no data")?;
    let root = src
        .read(at, GOOF_SIZE)
        .map_err(|e| anyhow::anyhow!("goof root: {e}"))?
        .to_vec();
    let (n, pages_at) = (u32_at(&root, GOOF_PAGES), u32_at(&root, GOOF_PAGES + 4));
    let pages = if n > 0 {
        src.read(pages_at, n.saturating_mul(PAGE_SIZE as u32))
            .map_err(|e| anyhow::anyhow!("goof pages: {e}"))?
            .to_vec()
    } else {
        Vec::new()
    };
    let unic = TagId(u32_at(&root, GOOF_UNIC + 4));
    if unic == TagId::NULL {
        bail!("the goof names no unic");
    }
    Ok(Facts {
        goof: *goof,
        root,
        pages,
        unic,
    })
}

/// Tags added or changed by the settings generator.
pub struct Injection {
    /// Each `sily` added, by tag name.
    pub injected: Vec<String>,
    pub changed: Vec<TagId>,
    /// The `goof`, whose old bytes the blocks left in place point into.
    pub templates: BTreeSet<TagId>,
}

/// Add a `sily` for each setting of `docs` and a page for each doc, to a
/// map decomposed from the snapshot that supplied `facts`.
pub fn add_settings_to(
    set: &mut TagSet,
    facts: &Facts,
    docs: &[SettingsDoc],
) -> Result<Injection> {
    check_all(docs).map_err(anyhow::Error::msg)?;
    let pinned = set
        .pinned
        .as_mut()
        .context("a decomposed map has its image")?;
    pinned.clear_index_tail();
    pinned.index_entries_end = pinned.index.len() as u32;
    set.check_tag_memory = false;
    set.add_group(SILY, None, None);

    let old = facts.pages.len() / PAGE_SIZE;
    let mut bytes = facts.pages.clone();
    bytes.resize(bytes.len() + PAGE_SIZE * docs.len(), 0);
    let mut pages = Block::new(bytes);
    let mut injected = Vec::new();
    for (i, d) in docs.iter().enumerate() {
        let rows = d.rows();
        let mut refs = Block::zeroed(8 * rows.len());
        for (j, s) in rows.iter().enumerate() {
            let name = tag_name(&d.page, &s.key);
            if set.find(SILY, &name).is_some() {
                bail!("{}: the map has a sily {name} already", d.page);
            }
            let id = set.add_tag(
                SILY,
                &name,
                TagPayload::Built(sily_block(&d.page, s, facts.unic)),
            )?;
            refs.tag_ref(8 * j as u32, id);
            injected.push(name);
        }
        let at = (old + i) * PAGE_SIZE;
        pages.put_u32(at, d.page_id);
        pages.block((at + PAGE_SETTINGS) as u32, rows.len() as u32, refs);
    }
    let tag = set.tag_mut(facts.goof).context("the goof left the set")?;
    let TagPayload::Pinned { address, bytes } = &tag.payload else {
        bail!("the goof is not pinned");
    };
    // The old pages' refs blocks and the root's other blocks are read at
    // their old addresses. Once the goof is a block tree its old range is
    // free space the builder hands to the next built tags (the new `sily`),
    // which would overwrite them; the range stays, owned by no tag.
    let old_range = (*address, bytes.clone());
    let mut root = bytes.clone();
    if root.len() < GOOF_PAGES + 8 {
        bail!("a goof root is {} bytes", root.len());
    }
    root[GOOF_PAGES..GOOF_PAGES + 8].fill(0);
    let mut root = Block::new(root);
    root.block(GOOF_PAGES as u32, (old + docs.len()) as u32, pages);
    tag.payload = TagPayload::Built(root);
    set.pinned
        .as_mut()
        .context("a decomposed map has its image")?
        .unowned
        .push(old_range);
    Ok(Injection {
        injected,
        changed: vec![facts.goof],
        templates: BTreeSet::from([facts.goof]),
    })
}

/// `original` (a map) with our pages, for tests and tools.
pub fn add_settings(original: &[u8], docs: &[SettingsDoc]) -> Result<Vec<u8>> {
    let mut map = Map::from_reader(std::io::Cursor::new(original)).context("not a map")?;
    let facts = read_facts(&mut map)?;
    let mut set = TagSet::from_map(&mut map).context("decomposing the map")?;
    add_settings_to(&mut set, &facts, docs)?;
    Ok(set.build().context("building the map")?.0)
}

const GOOF_BUILTINS: usize = 0x28;
const BUILTIN_SIZE: usize = 0x14;
const BUILTIN_PAIRS: usize = 0x08;
const PAIR_SIZE: usize = 8;

/// What [`check_goof`] walked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GoofCheck {
    pub pages: usize,
    pub refs: usize,
    pub options: usize,
    pub builtins: usize,
    pub pairs: usize,
}

/// The `goof` read the way the game reads it: the pages (`+0x18`), each
/// page's `sily` refs and each `sily`'s options as
/// `community_variants::offered` walks them, and the built-ins (`+0x28`)
/// with their `(setting, value)` pairs as `0x149f88` walks them. Every
/// block must lie in the map's metadata and, where a tag's payload holds
/// it, in the payload of its owner (the goof or the `sily`): a block inside
/// another tag was overwritten when the map was laid out. A failure names
/// the block and its address.
pub fn check_goof<R: Read + Seek>(map: &mut Map<R>) -> Result<GoofCheck, String> {
    let space = map.metadata_space().ok_or("the map has no metadata")?;
    let end = space.file_offset + u64::from(space.size);
    let mut meta = Vec::new();
    let mut at = space.file_offset;
    while at < end {
        let n = (end - at).min(16 << 20);
        let chunk = map
            .read_file_range(at, n)
            .map_err(|e| format!("reading the metadata: {e}"))?;
        meta.extend(chunk);
        at += n;
    }
    // Every tag payload in the metadata: (address, size, tag).
    let spans: Vec<(u32, u32, TagId)> = map
        .tags()
        .iter()
        .filter_map(|t| {
            let l = t.location?;
            (l.space == space && l.size > 0).then_some((l.address, l.size, t.id))
        })
        .collect();
    let goofs: Vec<(u32, TagId)> = map
        .tags()
        .iter()
        .filter(|t| t.group == ui::VARIANT_SETTINGS)
        .filter_map(|t| Some((t.location?.address, t.id)))
        .collect();
    let [(goof, goof_id)] = goofs.as_slice() else {
        return Err(format!("the map has {} goof tags, expected 1", goofs.len()));
    };
    let (goof, goof_id) = (*goof, *goof_id);
    let sily_at = |id: TagId| -> Option<u32> {
        let t = map.tag(id).ok().filter(|t| t.group == SILY)?;
        Some(t.location?.address)
    };
    // `len` bytes at `address`: in the metadata, and in no payload but
    // `owner`'s.
    let read = |what: &str, address: u32, len: usize, owner: TagId| -> Result<Vec<u8>, String> {
        let lo = address.checked_sub(space.virtual_base).map(|v| v as usize);
        let hi = lo.and_then(|lo| lo.checked_add(len));
        let (lo, hi) = match (lo, hi) {
            (Some(lo), Some(hi)) if hi <= meta.len() => (lo, hi),
            _ => {
                return Err(format!(
                    "{what}: {len:#x} bytes at {address:#x} are outside the metadata ({:#x}..{:#x})",
                    space.virtual_base,
                    u64::from(space.virtual_base) + meta.len() as u64
                ));
            }
        };
        let end = u64::from(address) + len as u64;
        if let Some(&(a, n, t)) = spans.iter().find(|&&(a, n, t)| {
            t != owner
                && len > 0
                && u64::from(address) < u64::from(a) + u64::from(n)
                && u64::from(a) < end
        }) {
            return Err(format!(
                "{what}: {len:#x} bytes at {address:#x} lie in tag {t:?}'s payload ({a:#x}+{n:#x}), not its owner's"
            ));
        }
        Ok(meta[lo..hi].to_vec())
    };
    let word = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let block = |what: &str, b: &[u8], at: usize| -> Result<(usize, u32), String> {
        let (n, p) = (word(b, at) as usize, word(b, at + 4));
        if n > 0x10000 {
            return Err(format!("{what}: count {n:#x} at +{at:#x}, pointer {p:#x}"));
        }
        if n > 0 && p == 0 {
            return Err(format!("{what}: {n} entries at a null pointer"));
        }
        Ok((n, p))
    };
    let mut out = GoofCheck::default();
    let root = read("the goof root", goof, GOOF_SIZE as usize, goof_id)?;
    let (n, at) = block("the goof's pages", &root, GOOF_PAGES)?;
    let pages = read("the goof's pages", at, n * PAGE_SIZE, goof_id)?;
    out.pages = n;
    for (p, page) in pages.chunks_exact(PAGE_SIZE).enumerate() {
        let what = format!("page {p} (id {})", word(page, 0));
        let (m, refs_at) = block(&what, page, PAGE_SETTINGS)?;
        let refs = read(&format!("{what}: refs"), refs_at, m * 8, goof_id)?;
        for (r, rf) in refs.chunks_exact(8).enumerate() {
            let datum = word(rf, 4);
            if datum == u32::MAX {
                continue;
            }
            let what = format!("{what}, ref {r} (tag {datum:#x})");
            let id = TagId(datum);
            let addr = sily_at(id).ok_or_else(|| format!("{what}: not a sily in the map"))?;
            let sily = read(&format!("{what}: sily"), addr, SILY_SIZE, id)?;
            let (k, opts_at) = block(&format!("{what}: options"), &sily, SILY_OPTIONS as usize)?;
            read(&format!("{what}: options"), opts_at, k * OPTION_SIZE, id)?;
            out.refs += 1;
            out.options += k;
        }
    }
    let (n, at) = block("the goof's built-ins", &root, GOOF_BUILTINS)?;
    let builtins = read("the goof's built-ins", at, n * BUILTIN_SIZE, goof_id)?;
    out.builtins = n;
    for (i, e) in builtins.chunks_exact(BUILTIN_SIZE).enumerate() {
        let what = format!("built-in {i}");
        let (k, pairs_at) = block(&format!("{what}: pairs"), e, BUILTIN_PAIRS)?;
        read(&format!("{what}: pairs"), pairs_at, k * PAIR_SIZE, goof_id)?;
        out.pairs += k;
    }
    Ok(out)
}
