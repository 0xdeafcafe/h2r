//! A Halo 2 Vista map as an Xbox-layout map: each own tag of the Vista map
//! taken to the Xbox layout ([`convert::to_xbox`], then [`raws::to_xbox`]),
//! every other tag from the Xbox tag store, and the closure laid out by
//! `tag_repo_build::build::from_source`.
//!
//! [`VistaImport`] is the [`TagSource`] the builder reads: the Vista map's
//! own tags converted, the groups with no Xbox form of the Vista tag
//! (`spas`, `vrtx`, `stem`) and every key the map does not own from the
//! base, and the Vista mouse cursors (`mcsr`) left out. An own `shad` the
//! base lacks is refitted onto the base's template ([`import_shaders`]).
//! [`to_xbox_map`] builds the map and refuses it with every tag that does
//! not import listed.
//!
//! See `docs/formats/map/vista-import.md`.
use crate::convert::{self, MCSR};
use crate::import_shaders::{self, How};
use crate::import_sounds::{SND, Settled, settle};
use crate::raws;
use crate::source::VistaMccSource;
use map::{FourCC, ResourceFile, TagId};
use vista_mcc_map::{VistaMccKind, VistaMccMap};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::Path;
use tag_repo_build::build::{BuildOptions, RAW_ALIGN, to_tag_set};
use tags::localization::matg_locale_raw_len;
use tags::repo::{Body, Error, LooseTag, LowDetail, Origin, RawRes, Region, Result, TagKey, TagRepo, TagSource, Value, sha256};
use tags::schema::{Field, Schema};

/// Groups never taken from the Vista map: their Vista form is not a
/// conversion of the Xbox one, so the base's tag of the same key is used.
pub const FROM_BASE: [&[u8; 4]; 3] = [b"spas", b"vrtx", b"stem"];

/// The shader group: an own `shad` the base lacks is converted and refitted
/// onto the base's template ([`import_shaders::to_xbox_shader`],
/// [`ImportReport::vista_shaders`]).
pub const SHAD: FourCC = FourCC(*b"shad");

/// The globals group.
const MATG: FourCC = FourCC(*b"matg");

/// The bitmap group: a bitmap an own `ltmp` names is a lightmap, its pages
/// made P8 ([`raws::to_xbox_with_lightmap`]).
const BITM: FourCC = FourCC(*b"bitm");

/// The lightmap group, which pairs each page with a palette.
const LTMP: FourCC = FourCC(*b"ltmp");

/// The sound gestalt group: the base's is a root of the build; the map's own
/// is settled into it ([`crate::import_sounds::settle`]).
pub const UGH: FourCC = FourCC(*b"ugh!");

/// A structure BSP and its lightmap put back in a BSP region. A Vista map
/// holds them as ordinary tags and its scenario's descriptor as three zeros
/// (`lay.rs`); the Xbox game loads a BSP as a region the descriptor names
/// and stops the level on a zero one. An `sbsp` or `ltmp` is marked as the
/// region's, and each scenario element that names an `sbsp` gets its
/// descriptor back ([`Value::Bsp`], which the builder fills).
pub(crate) fn region_bsps(tag: &mut LooseTag) {
    let group = tag.key.group;
    let Body::Tree(tree) = &mut tag.body else { return };
    match &group.0 {
        b"sbsp" | b"ltmp" => tree.region = Region::Bsp,
        b"scnr" => {
            let Some(root) = Schema::builtin().groups.get(&group) else { return };
            // Each root block whose element holds a descriptor.
            let blocks = root.fields.iter().filter_map(|(&o, f)| match f {
                Field::Block(child) => {
                    let (&at, _) = child.fields.iter().find(|(_, f)| matches!(f, Field::Bsp))?;
                    Some((o, at))
                }
                _ => None,
            });
            for (block, at) in blocks {
                let child = tree.nodes[0].fields.iter().find_map(|(o, v)| match v {
                    Value::Block(n) if *o == block => Some(*n as usize),
                    _ => None,
                });
                let Some(node) = child.and_then(|n| tree.nodes.get_mut(n)) else { continue };
                let size = node.size;
                let named: Vec<u32> = (0..node.count)
                    .map(|i| i * size)
                    .filter(|&e| {
                        let mut within = node.fields.iter().filter(|(o, _)| (e..e + size).contains(o));
                        let (mut names, mut has) = (false, false);
                        for (_, v) in &mut within {
                            names |= matches!(v, Value::Ref(r) if &r.group.0 == b"sbsp");
                            has |= matches!(v, Value::Bsp);
                        }
                        names && !has
                    })
                    .collect();
                for e in named {
                    node.fields.push((e + at, Value::Bsp));
                }
                node.fields.sort_by_key(|f| f.0);
            }
        }
        _ => {}
    }
}

/// Whether `group`'s tags always come from the base.
pub fn from_base(group: FourCC) -> bool {
    FROM_BASE.iter().any(|g| group == FourCC(**g))
}

/// What an import did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Own tags of the Vista map converted to the Xbox layout.
    pub converted: usize,
    /// Tags read from the base: keys the map does not own, and own tags of
    /// the [`FROM_BASE`] groups.
    pub from_base: Vec<TagKey>,
    /// Own tags left out of the Xbox map (the `mcsr` mouse cursors).
    pub dropped: Vec<TagKey>,
    /// Own `shad` tags the base lacks, converted and refitted onto the
    /// base's template, with how ([`import_shaders::to_xbox_shader`]).
    pub vista_shaders: Vec<(TagKey, How)>,
    /// Tags that do not import, with the reason.
    pub refused: Vec<(TagKey, String)>,
    /// Tags only Vista's shared map holds (in neither the map nor the
    /// base), each with the tag that names it. The built map leaves them
    /// out: every reference to one is null.
    pub absent: Vec<(TagKey, TagKey)>,
    /// Own sounds settled into the map's gestalt ([`crate::import_sounds::settle`]);
    /// 0 from [`VistaImport::report`], which builds nothing.
    pub sounds: usize,
    /// Sounds taken from the base that the shared map does not hold,
    /// settled into the map's gestalt from the gestalt of the Xbox map
    /// that holds each ([`to_xbox_map_over_store`]).
    pub store_sounds: usize,
    /// Own lightmap pages made P8 through their `ltmp` palette
    /// ([`raws::to_xbox_with_lightmap`]).
    pub lightmap_pages_p8: usize,
    /// Each own lightmap page that is not exactly Vista's in the Xbox form
    /// ([`raws::LightmapPage::approximated`]), with its bitmap: texels off
    /// the palette, a palette left unused, or no render info naming it.
    pub lightmap_pages: Vec<(TagKey, raws::LightmapPage)>,
}

/// What [`VistaImport::closure`] reached.
#[derive(Clone, Debug, Default)]
pub struct Reached {
    /// The tags, roots first and then breadth first.
    pub tags: Vec<LooseTag>,
    /// The tags that do not import, with the reason.
    pub failed: Vec<(TagKey, String)>,
    /// The keys in neither the Vista map nor the base (tags only Vista's
    /// shared map holds, and the dropped mouse cursors), each with the
    /// first tag that names it. A root is never here: it fails.
    pub absent: Vec<(TagKey, TagKey)>,
}

/// A Vista map's tags in the Xbox layout, over an Xbox tag store.
pub struct VistaImport<'a> {
    src: VistaMccSource<'a>,
    base: &'a mut dyn TagSource,
    kind: VistaMccKind,
    own: HashSet<TagKey>,
    /// Own keys, in slot order, less the dropped ones.
    keys: Vec<TagKey>,
    dropped: Vec<TagKey>,
    /// Own tags converted so far.
    done: HashMap<TagKey, LooseTag>,
    /// Resources the conversion made, by hash.
    made: HashMap<[u8; 32], Vec<u8>>,
    /// Resources of converted tags still read from the Vista map.
    own_raws: HashSet<[u8; 32]>,
    from_base: BTreeSet<TagKey>,
    refused: BTreeMap<TagKey, String>,
    /// Keys [`VistaImport::closure`] found in neither side, by the tag naming each.
    absent: BTreeMap<TagKey, TagKey>,
    /// Own shaders refitted, and how.
    shaders: BTreeMap<TagKey, How>,
    /// What the base's shaders usually hold, learned on the first
    /// approximated shader.
    usual: import_shaders::Usual,
    /// The Vista shared caches given to the source, read for a shader
    /// template the map leaves to Vista's shared map; opened on first use.
    donors: Option<Vec<VistaMccSource<'a>>>,
    /// The palettes the own `ltmp` tags pair each lightmap bitmap's pages
    /// with, by bitmap; read on the first own `bitm`.
    lightmaps: Option<HashMap<TagKey, raws::LightmapPages>>,
    /// How each own lightmap bitmap's pages went, by bitmap.
    pages: BTreeMap<TagKey, Vec<raws::LightmapPage>>,
}

impl<'a> VistaImport<'a> {
    /// The tags of `src`'s map over `base`, the Xbox tag store.
    pub fn new(src: VistaMccSource<'a>, base: &'a mut dyn TagSource) -> Self {
        let kind = src.map().kind();
        let all = src.keys();
        let own = all.iter().cloned().collect();
        let (dropped, keys): (Vec<TagKey>, Vec<TagKey>) = all.into_iter().partition(|k| k.group == MCSR);
        VistaImport {
            src,
            base,
            kind,
            own,
            keys,
            dropped,
            done: HashMap::new(),
            made: HashMap::new(),
            own_raws: HashSet::new(),
            from_base: BTreeSet::new(),
            refused: BTreeMap::new(),
            absent: BTreeMap::new(),
            shaders: BTreeMap::new(),
            usual: import_shaders::Usual::new(),
            donors: None,
            lightmaps: None,
            pages: BTreeMap::new(),
        }
    }

    /// The Vista map.
    pub fn map(&self) -> &'a VistaMccMap {
        self.src.map()
    }

    /// The keys of the shared map the Vista map names (served by the base).
    pub fn shared_keys(&self) -> &[TagKey] {
        self.src.shared_keys()
    }

    /// What the reads so far did.
    pub fn report(&self) -> ImportReport {
        ImportReport {
            converted: self.done.len(),
            from_base: self.from_base.iter().cloned().collect(),
            dropped: self.dropped.clone(),
            vista_shaders: self.shaders.iter().map(|(k, h)| (k.clone(), *h)).collect(),
            refused: self.refused.iter().map(|(k, why)| (k.clone(), why.clone())).collect(),
            absent: self.absent.iter().map(|(k, by)| (k.clone(), by.clone())).collect(),
            sounds: 0,
            store_sounds: 0,
            lightmap_pages_p8: self
                .pages
                .values()
                .flatten()
                .filter(|p| matches!(p.how, raws::PageHow::Palette { .. }))
                .count(),
            lightmap_pages: self
                .pages
                .iter()
                .flat_map(|(k, pages)| pages.iter().filter(|p| p.approximated()).map(move |p| (k.clone(), p.clone())))
                .collect(),
        }
    }

    /// Note `key` as refused for `why`; the error to return.
    fn refuse(&mut self, key: &TagKey, why: String) -> Error {
        self.refused.insert(key.clone(), why.clone());
        Error::Invalid(why)
    }

    /// Own tag `key` in the Xbox layout, its resources in the Xbox form.
    fn convert(&mut self, key: &TagKey) -> Result<LooseTag> {
        let tag = self
            .src
            .read(key)?
            .ok_or_else(|| Error::Invalid(format!("{key}: the map lists the tag but holds no data for it")))?;
        let xbox = convert::to_xbox(&tag, self.kind)?;
        // A lightmap bitmap's pages are P8 through their `ltmp` palettes.
        let lightmap = if key.group == BITM { self.lightmap_of(key)? } else { None };
        let mut made: HashMap<[u8; 32], Vec<u8>> = xbox.raws.iter().map(|b| (sha256(b), b.clone())).collect();
        let src = &mut self.src;
        let done = raws::to_xbox_with_lightmap(&xbox.tag, self.kind, lightmap.as_ref(), &mut |r: &RawRes| {
            match made.get(&r.hash) {
                Some(b) => Ok(b.clone()),
                None => src.raw(r),
            }
        })?;
        if lightmap.is_some() {
            self.pages.insert(key.clone(), done.pages);
        }
        made.extend(done.made.into_iter().map(|(r, b)| (r.hash, b)));
        let mut tag = done.tag;
        // A resource neither step made is the Vista map's (or a Vista
        // shared cache's): its bytes are copied into the new map.
        if let Body::Tree(t) = &mut tag.body {
            for r in &mut t.raws {
                if !made.contains_key(&r.hash) {
                    self.own_raws.insert(r.hash);
                    r.origin = Origin::Local;
                }
            }
        }
        self.made.extend(made);
        region_bsps(&mut tag);
        Ok(tag)
    }

    /// What the own `ltmp` tags pair the pages of bitmap `key` with; `None`
    /// when no own `ltmp` names it. Every own `ltmp` is read once, on the
    /// first call.
    fn lightmap_of(&mut self, key: &TagKey) -> Result<Option<raws::LightmapPages>> {
        if self.lightmaps.is_none() {
            let mut all: HashMap<TagKey, raws::LightmapPages> = HashMap::new();
            let ltmps: Vec<TagKey> = self.keys.iter().filter(|k| k.group == LTMP).cloned().collect();
            for k in ltmps {
                let Some(tag) = self.src.read(&k)? else { continue };
                for (bitmap, pages) in raws::lightmap_pages(&tag)? {
                    all.entry(bitmap).or_default().merge(pages);
                }
            }
            self.lightmaps = Some(all);
        }
        Ok(self.lightmaps.as_ref().and_then(|m| m.get(key)).cloned())
    }

    /// The Vista template `key` as a Vista shared cache given to the source
    /// holds it. Templates of one name are one tag across the maps of a
    /// build, so a main menu's stands in for the shared map's.
    fn donor_template(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        if self.donors.is_none() {
            let maps = self.src.cache_maps();
            self.donors = Some(maps.into_iter().map(VistaMccSource::new).collect::<Result<_>>()?);
        }
        for donor in self.donors.iter_mut().flatten() {
            if let Some(stem) = donor.read(key)? {
                return Ok(Some(stem));
            }
        }
        Ok(None)
    }

    /// Own `shad` `tag`, in the Xbox layout, refitted onto the base's
    /// template of the key it names, or the one [`import_shaders::nearest_template`]
    /// names for a template the base lacks.
    fn refit(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let named = import_shaders::template(&tag)?;
        // None: the template is in Vista's shared map and no map at hand
        // holds it; the shader is approximated.
        let vista = match self.src.read(&named)? {
            Some(stem) => Some(stem),
            None => self.donor_template(&named)?,
        };
        let xbox = match self.base.read(&named)? {
            Some(s) => s,
            None => {
                let near = import_shaders::nearest_template(&named).ok_or_else(|| {
                    Error::Invalid(format!(
                        "{}: the Xbox tag store has no template {named}, and none is named nearest",
                        tag.key
                    ))
                })?;
                self.base.read(&near)?.ok_or_else(|| {
                    Error::Invalid(format!(
                        "{}: the Xbox tag store has neither template {named} nor its nearest, {near}",
                        tag.key
                    ))
                })?
            }
        };
        let (base, usual) = (&mut *self.base, &mut self.usual);
        let refit = import_shaders::to_xbox_shader(&tag, vista.as_ref(), &xbox, &mut |k| {
            Ok(usual.of(&mut *base, k)?.cloned())
        })?;
        self.shaders.insert(tag.key.clone(), refit.how);
        Ok(refit.tag)
    }

    /// The roots of the map's build: the globals, the scenario and every
    /// sound gestalt the map names in the shared map (the base's). The map's
    /// own gestalt is not a root: [`crate::import_sounds::settle`] merges it.
    pub fn roots(&self) -> Result<Vec<TagKey>> {
        let map = self.src.map();
        let key_of = |id: TagId, what: &str| -> Result<TagKey> {
            let t = map
                .tag(id)
                .ok_or_else(|| Error::Invalid(format!("the Vista map's {what} datum {:#010x} names no tag", id.0)))?;
            Ok(TagKey::new(t.group, map.name(id.index()).unwrap_or_default()))
        };
        let mut roots = vec![key_of(map.globals(), "globals")?, key_of(map.scenario(), "scenario")?];
        let gestalts: BTreeSet<TagKey> = self
            .src
            .shared_keys()
            .iter()
            .filter(|k| k.group == UGH && !self.own.contains(*k))
            .cloned()
            .collect();
        roots.extend(gestalts);
        Ok(roots)
    }

    /// Every tag `roots` reach, read through this source, keeping on
    /// past a failure so every tag that does not import is listed. A key
    /// in neither the Vista map nor the base is not a failure unless it is
    /// a root: it is listed as absent, here and in [`ImportReport::absent`].
    pub fn closure(&mut self, roots: &[TagKey]) -> Reached {
        let mut out = Reached::default();
        let mut seen: HashSet<TagKey> = HashSet::new();
        let mut todo: VecDeque<(TagKey, Option<TagKey>)> = roots.iter().map(|k| (k.clone(), None)).collect();
        while let Some((key, from)) = todo.pop_front() {
            if !seen.insert(key.clone()) {
                continue;
            }
            match self.read(&key) {
                Ok(Some(tag)) => {
                    for r in tag.references() {
                        if !seen.contains(&r) {
                            todo.push_back((r, Some(key.clone())));
                        }
                    }
                    out.tags.push(tag);
                }
                Ok(None) => match from {
                    // The build nulls a reference to a tag it is not given.
                    Some(by) => {
                        if key.group != MCSR {
                            self.absent.insert(key.clone(), by.clone());
                        }
                        out.absent.push((key, by));
                    }
                    None => out.failed.push((key, "a root in neither the Vista map nor the Xbox tag store".into())),
                },
                Err(e) => out.failed.push((key, e.to_string())),
            }
        }
        out
    }

    /// Whether `key` is served by the base.
    fn based(&self, key: &TagKey) -> bool {
        !self.own.contains(key) || from_base(key.group)
    }
}

impl TagSource for VistaImport<'_> {
    /// The map's own keys, less the dropped `mcsr` tags.
    fn keys(&self) -> Vec<TagKey> {
        self.keys.clone()
    }

    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        if !self.own.contains(key) {
            let tag = self.base.read(key)?;
            if tag.is_some() {
                self.from_base.insert(key.clone());
            }
            return Ok(tag);
        }
        if key.group == MCSR {
            return Ok(None);
        }
        if from_base(key.group) {
            return match self.base.read(key)? {
                Some(tag) => {
                    self.from_base.insert(key.clone());
                    Ok(Some(tag))
                }
                None => Err(self.refuse(
                    key,
                    format!(
                        "{key}: a Vista `{}` is not taken; the Xbox tag store has no tag of this key",
                        key.group
                    ),
                )),
            };
        }
        // A shader compiled against Vista's templates does not fit the Xbox
        // ones; the store's shader of the same key is the Xbox build of it.
        if key.group == SHAD
            && let Some(tag) = self.base.read(key)?
        {
            self.from_base.insert(key.clone());
            return Ok(Some(tag));
        }
        if let Some(tag) = self.done.get(key) {
            return Ok(Some(tag.clone()));
        }
        let got = self
            .convert(key)
            .and_then(|tag| if key.group == SHAD { self.refit(tag) } else { Ok(tag) });
        match got {
            Ok(tag) => {
                self.refused.remove(key);
                self.done.insert(key.clone(), tag.clone());
                Ok(Some(tag))
            }
            Err(e) => Err(self.refuse(key, e.to_string())),
        }
    }

    fn raw(&mut self, raw: &RawRes) -> Result<Vec<u8>> {
        if let Some(b) = self.made.get(&raw.hash) {
            return Ok(b.clone());
        }
        if self.own_raws.contains(&raw.hash) {
            return self.src.raw(raw);
        }
        self.base.raw(raw)
    }

    /// The base's: the Xbox group table.
    fn groups(&self) -> Vec<map::TagGroup> {
        self.base.groups()
    }

    fn low_detail_region(&mut self, key: &TagKey) -> Result<Option<LowDetail>> {
        if self.based(key) {
            return self.base.low_detail_region(key);
        }
        Ok(None)
    }
}

/// `map`, a Vista map, as an Xbox map: the closure of its globals, its
/// scenario and the shared map's sound gestalt through [`VistaImport`] over
/// `base`, laid out by `tag_repo_build::build::from_source`, its own sounds
/// settled into that gestalt ([`crate::import_sounds::settle`]), and built. `caches`
/// are the Vista shared caches its raw pointers name. The name, cache
/// type, scenario and globals are the Vista header's; the rest of
/// `template` is kept. A tag that does not import fails the call, which
/// lists every such tag. A tag only Vista's shared map holds is left out,
/// its references null, and listed in [`ImportReport::absent`].
pub fn to_xbox_map(
    map: &VistaMccMap,
    caches: &[(ResourceFile, &VistaMccMap)],
    base: &mut dyn TagSource,
    template: &BuildOptions,
) -> Result<(Vec<u8>, ImportReport)> {
    let mut src = VistaMccSource::new(map)?;
    for (file, cache) in caches {
        src.set_cache(*file, cache);
    }
    to_xbox_map_from(src, base, template)
}

/// [`to_xbox_map`] from a [`VistaMccSource`] already set up (its layouts and
/// caches).
pub fn to_xbox_map_from(
    src: VistaMccSource<'_>,
    base: &mut dyn TagSource,
    template: &BuildOptions,
) -> Result<(Vec<u8>, ImportReport)> {
    to_xbox_map_with(src, base, template, &mut |_, _, _, _| Ok(0))
}

/// What [`to_xbox_map_with`] runs on the set before it is built: the set,
/// the closure's tags, the import as a source, the report so far.
type After<'f> = dyn FnMut(&mut map::build::TagSet, &[LooseTag], &mut dyn TagSource, &ImportReport) -> Result<usize> + 'f;

/// [`to_xbox_map_from`], with `after` run on the set once the own sounds
/// are settled and before it is built; what it returns is the report's
/// `store_sounds`.
fn to_xbox_map_with(
    src: VistaMccSource<'_>,
    base: &mut dyn TagSource,
    template: &BuildOptions,
    after: &mut After<'_>,
) -> Result<(Vec<u8>, ImportReport)> {
    let map = src.map();
    let h = map.header();
    let key_of = |id: TagId, what: &str| -> Result<TagKey> {
        let t = map
            .tag(id)
            .ok_or_else(|| Error::Invalid(format!("the Vista map's {what} datum {:#010x} names no tag", id.0)))?;
        Ok(TagKey::new(t.group, map.name(id.index()).unwrap_or_default()))
    };
    let scenario = key_of(map.scenario(), "scenario")?;
    let globals = key_of(map.globals(), "globals")?;
    let opts = BuildOptions {
        cache_type: h.cache_type,
        name: h.name.clone(),
        scenario: scenario.clone(),
        globals: globals.clone(),
        ..template.clone()
    };
    let name = h.name.clone();
    let mut import = VistaImport::new(src, base);
    let roots = import.roots()?;
    let reached = import.closure(&roots);
    if !reached.failed.is_empty() {
        let lines: Vec<String> = reached
            .failed
            .iter()
            .map(|(k, why)| {
                let k = k.to_string();
                if why.starts_with(&k) { why.clone() } else { format!("{k}: {why}") }
            })
            .collect();
        return Err(Error::Invalid(format!(
            "{name}: {} tags do not import:\n{}",
            reached.failed.len(),
            lines.join("\n")
        )));
    }
    // The closure as read above; the build nulls each reference to an
    // absent tag (`BuildReport::dangling`).
    let (mut set, _) = to_tag_set(&mut import, &reached.tags, &opts)?;
    let settled = settle_own_sounds(&mut set, &mut import)?;
    let mut report = import.report();
    report.sounds = settled.sounds;
    report.store_sounds = after(&mut set, &reached.tags, &mut import, &report)?;
    let (bytes, _) = set.build()?;
    Ok((bytes, report))
}

/// The map's own sounds the set holds, settled into its gestalt from the
/// map's own one ([`crate::import_sounds::settle`]).
fn settle_own_sounds(set: &mut map::build::TagSet, import: &mut VistaImport<'_>) -> Result<Settled> {
    let own = import.keys();
    let sounds: Vec<TagKey> = own
        .iter()
        .filter(|k| k.group == SND && set.find(k.group, &k.path).is_some())
        .cloned()
        .collect();
    if sounds.is_empty() {
        return Ok(Settled::default());
    }
    let gestalts: Vec<&TagKey> = own.iter().filter(|k| k.group == UGH).collect();
    match gestalts[..] {
        [gestalt] => settle(set, import, gestalt, &sounds),
        _ => Err(Error::Invalid(format!(
            "{} own sounds and {} own sound gestalts; settling needs exactly one gestalt",
            sounds.len(),
            gestalts.len()
        ))),
    }
}

/// [`to_xbox_map`] over the Xbox tag store at `store`. The base is the
/// store as the shared map of the Vista map's mode reads it
/// (`TagRepo::gameplay`): a `snd!` is indices into its own map's gestalt,
/// so the sounds and the gestalt the import takes from the base must be
/// one map's. String IDs start from the store's; no header template and
/// no low-detail region are carried, so every low-detail picture is laid
/// into the new map's own region. Globals taken from the base get the
/// level's own locale tables (`tag_repo_build::locales::place`).
///
/// A main menu has no gameplay view and is refused. A `snd!` taken from
/// the base that the shared map does not hold (Vista's shared map holds
/// sounds the Xbox one leaves to its levels) indexes the gestalt of the
/// Xbox map that holds it: it is settled from that map's view of the store
/// ([`ImportReport::store_sounds`]). One no map of the store lists
/// fails the call, naming each.
pub fn to_xbox_map_over_store(
    map: &VistaMccMap,
    caches: &[(ResourceFile, &VistaMccMap)],
    store: &Path,
) -> Result<(Vec<u8>, ImportReport)> {
    let cache_type = map.header().cache_type;
    let mut base = TagRepo::gameplay(store, cache_type)?;
    let shared = base.gameplay_manifest(cache_type)?;
    let unset = TagKey::new(FourCC(*b"scnr"), "");
    let template = BuildOptions {
        cache_type,
        name: String::new(),
        scenario: unset.clone(),
        globals: unset,
        strings: base.strings()?,
        header_template: None,
        low_detail: None,
        index_word_14: shared.index_word_14,
    };
    let mut src = VistaMccSource::new(map)?;
    for (file, cache) in caches {
        src.set_cache(*file, cache);
    }
    let held: HashSet<&TagKey> = shared.tags.iter().map(|(k, _)| k).collect();
    to_xbox_map_with(src, &mut base, &template, &mut |set, tags, src, report| {
        // The base's globals point at the shared map's locale tables; a
        // level holds its own (`tag_repo_build::locales::place`).
        let based = tags.iter().find(|t| {
            t.key.group == MATG
                && set.find(t.key.group, &t.key.path) == Some(set.globals)
                && report.from_base.binary_search(&t.key).is_ok()
        });
        if let Some(globals) = based {
            tag_repo_build::locales::place(store, set, tags, src)?;
            localise_empty_locales(set, globals)?;
        }
        let strays: Vec<TagKey> = report
            .from_base
            .iter()
            .filter(|k| k.group == SND && !held.contains(k))
            .cloned()
            .collect();
        settle_from_other_maps(set, store, &strays)
    })
}

/// The empty locale tables of `globals` (a language with no strings), which
/// `tag_repo_build::locales::place` leaves pointing into the shared map:
/// each becomes an empty resource of the level, as its other locale tables
/// are, so every locale pointer of the level is into its own file.
fn localise_empty_locales(set: &mut map::build::TagSet, globals: &LooseTag) -> Result<()> {
    use map::build::{FixupKind, RawRef, TagPayload};
    let Some(root) = globals.tree().and_then(|t| t.nodes.first()) else {
        return Ok(());
    };
    for (offset, value) in &root.fields {
        if !matches!(value, Value::Raw(_)) || matg_locale_raw_len(&root.bytes, *offset) != Some(0) {
            continue;
        }
        let external = matches!(
            set.tag(set.globals).map(|t| &t.payload),
            Some(TagPayload::Built(b)) if b.fixups.iter().any(|f| {
                f.offset == *offset && matches!(f.kind, FixupKind::Raw(RawRef::External { .. }))
            })
        );
        if !external {
            continue;
        }
        let id = set.add_raw(Vec::new(), RAW_ALIGN);
        if let Some(TagPayload::Built(block)) = set.tag_mut(set.globals).map(|t| &mut t.payload) {
            block.fixups.retain(|f| f.offset != *offset);
            block.raw(*offset, RawRef::Local(id));
        }
    }
    Ok(())
}

/// `sounds`, each in `set` with the indices of some other Xbox map of the
/// store at `store`, settled into the set's gestalt: for each map (in name
/// order) whose manifest lists sounds still to do, those sounds are read
/// as that map reads them and their rows taken from its gestalt. The
/// count settled.
fn settle_from_other_maps(set: &mut map::build::TagSet, store: &Path, sounds: &[TagKey]) -> Result<usize> {
    if sounds.is_empty() {
        return Ok(0);
    }
    let repo = TagRepo::open(store)?;
    let mut left: BTreeSet<TagKey> = sounds.iter().cloned().collect();
    let mut done = 0;
    for name in repo.maps()? {
        if left.is_empty() {
            break;
        }
        // Another converter's level may keep a manifest this does not read.
        let Ok(manifest) = repo.manifest(&name) else { continue };
        let listed: HashSet<&TagKey> = manifest.tags.iter().map(|(k, _)| k).collect();
        let here: Vec<TagKey> = left.iter().filter(|k| listed.contains(k)).cloned().collect();
        let gestalts: Vec<&TagKey> = manifest.tags.iter().map(|(k, _)| k).filter(|k| k.group == UGH).collect();
        let (false, [gestalt]) = (here.is_empty(), &gestalts[..]) else { continue };
        let mut view = TagRepo::for_map(store, &name)?;
        done += settle(set, &mut view, gestalt, &here)?.sounds;
        for k in &here {
            left.remove(k);
        }
    }
    if !left.is_empty() {
        let lines: Vec<String> = left.iter().map(ToString::to_string).collect();
        return Err(Error::Invalid(format!(
            "{} sounds are in no map of the store with a sound gestalt, so their rows cannot be read:\n{}",
            left.len(),
            lines.join("\n")
        )));
    }
    Ok(done)
}
