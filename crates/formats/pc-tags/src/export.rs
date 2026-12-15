//! An Xbox-layout tag set exported as a Halo 2 Vista or MCC map
//! ([`to_pc_map`]).
//!
//! The closure of the roots is walked once. Each key is, in this order:
//! a shared slot (a key of [`ExportOptions::shared`]); a tag taken from a
//! donor map ([`FROM_DONOR`], and whatever a donor's tag names that a donor
//! holds); removed (a group this engine added, as `tags::cache_export`
//! removes for the Xbox, with every reference to it nulled); or read from
//! the source, cut back to its retail root, and converted
//! ([`crate::convert`], then [`crate::raws`]). A `shad` whose template
//! neither a donor nor the shared map holds is first refitted onto the
//! nearest template a donor holds ([`Refitted`],
//! [`crate::import_shaders::to_vista_shader`]). Every refusal is collected
//! before anything is laid out; then [`crate::lay::to_pc_set`] and
//! [`map_pc::build::PcSet::build`].
//!
//! See `docs/formats/map/cache-targets.md`, "Vista and MCC".
use crate::convert::{self, MCSR};
use crate::import_shaders::{self, How, STEM, Usual};
use crate::lay::{PcOptions, pc_groups, to_pc_set};
use crate::source::PcSource;
use crate::{Table, raws};
use map::target::is_retail_group;
use map::{CacheType, FourCC, TagGroup, TagId};
use map_pc::{PcKind, PcMap};
use std::collections::{HashMap, HashSet, VecDeque};
use tags::cache_export::MARKS;
use tags::defs::Defs;
use tags::repo::{Body, Error, LooseTag, RawRes, Result, TagKey, TagSource, Value};
use tags::schema::Schema;

/// Groups taken whole from a donor map: the shader templates and passes
/// (NV2A programs have no PC form) and the mouse cursor (Xbox maps have
/// none).
pub const FROM_DONOR: [FourCC; 4] = [FourCC(*b"spas"), FourCC(*b"vrtx"), FourCC(*b"stem"), MCSR];

/// What [`to_pc_map`] needs besides the tags.
#[derive(Clone, Debug)]
pub struct ExportOptions<'a> {
    /// Which engine's container and layouts.
    pub kind: PcKind,
    /// Cache purpose.
    pub cache_type: CacheType,
    /// Internal name, under 32 bytes.
    pub name: String,
    /// The scenario (always followed, with the roots).
    pub scenario: TagKey,
    /// The globals (always followed, with the roots).
    pub globals: TagKey,
    /// Creation time, a FILETIME.
    pub created: u64,
    /// The string ids to start from, by index.
    pub strings: Vec<Option<String>>,
    /// PC maps of `kind` whose tags fill [`FROM_DONOR`] groups, by key;
    /// the first that holds a key gives it.
    pub donors: &'a [&'a PcMap],
    /// The target's shared map's tags and their datums: these keys are
    /// not converted and stay shared slots.
    pub shared: Vec<(TagKey, TagId)>,
    /// The game's bump palette (`tags::lighting::scene_palette` of the
    /// Xbox disc's `default.xbe`), which P8 bump images widen through;
    /// `None` refuses them.
    pub bump_palette: Option<[u32; 256]>,
}

/// What [`to_pc_map`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportReport {
    /// Tags read from the source and converted.
    pub converted: usize,
    /// Tags taken from a donor, in the order reached.
    pub from_donor: Vec<TagKey>,
    /// Keys of the shared map the set names, in the order reached.
    pub shared: Vec<TagKey>,
    /// Tags of groups this engine added (or aliases of them), left out
    /// with every reference to them nulled.
    pub removed: Vec<TagKey>,
    /// Shaders refitted onto another template, in the order reached:
    /// their own is in no donor map and not in the shared map.
    pub refitted: Vec<Refitted>,
    /// What cannot be exported, each with why. A call with any fails.
    pub refused: Vec<(TagKey, String)>,
}

/// A shader exported on another template than its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refitted {
    /// The `shad`.
    pub shader: TagKey,
    /// The Xbox template it names, which no Vista map at hand holds.
    pub own: TagKey,
    /// The donor's template it is exported on.
    pub onto: TagKey,
    /// How it was fitted: `Copied`, `Reslotted` or `Approximated`, with
    /// the slots defaulted.
    pub how: How,
}

/// The closure of `roots` (and the scenario and globals) in `src`, Xbox
/// layout, as an `opts.kind` map file. Fails listing every refusal.
pub fn to_pc_map(
    src: &mut dyn TagSource,
    roots: &[TagKey],
    opts: &ExportOptions,
) -> Result<(Vec<u8>, ExportReport)> {
    to_pc_map_with(Table::builtin(), &crate::schema, src, roots, opts)
}

/// [`to_pc_map`] by `table`, reading donors with `schema`.
pub(crate) fn to_pc_map_with(
    table: &Table,
    schema: &dyn Fn(PcKind) -> Schema,
    src: &mut dyn TagSource,
    roots: &[TagKey],
    opts: &ExportOptions,
) -> Result<(Vec<u8>, ExportReport)> {
    let kind = opts.kind;
    let mut donors = Vec::with_capacity(opts.donors.len());
    if !opts.donors.is_empty() {
        let pc = schema(kind);
        for (i, d) in opts.donors.iter().enumerate() {
            if d.kind() != kind {
                return Err(Error::Invalid(format!(
                    "donor map {i} is a {} map; the export is for {kind}",
                    d.kind()
                )));
            }
            donors.push(PcSource::with_schema(d, pc.clone())?);
        }
    }
    let shared: HashSet<&TagKey> = opts.shared.iter().map(|(k, _)| k).collect();
    let table_groups = pc_groups();
    let in_pc_table = |g: FourCC| table_groups.iter().any(|t| t.class == g);
    let port_only = |g: FourCC| !is_retail_group(g) && !in_pc_table(g);

    let mut report = ExportReport::default();
    let mut templates = Templates::default();
    let mut tags: Vec<LooseTag> = Vec::new();
    let mut made: HashMap<[u8; 32], Vec<u8>> = HashMap::new();
    let mut seen: HashSet<TagKey> = HashSet::new();
    // The palettes each `ltmp` read so far pairs its bitmap's pages with,
    // by bitmap: a lightmap bitmap is reached from its `ltmp`.
    let mut lightmaps: HashMap<TagKey, raws::LightmapPages> = HashMap::new();
    // (key, the tag naming it, whether that tag came from a donor)
    let mut todo: VecDeque<(TagKey, Option<TagKey>, bool)> = roots
        .iter()
        .chain([&opts.scenario, &opts.globals])
        .map(|k| (k.clone(), None, false))
        .collect();
    while let Some((key, from, by_donor)) = todo.pop_front() {
        if !seen.insert(key.clone()) {
            continue;
        }
        let named = from.as_ref().map(|f| format!(" (named by {f})")).unwrap_or_default();
        if shared.contains(&key) {
            report.shared.push(key);
            continue;
        }
        let donor_group = FROM_DONOR.contains(&key.group);
        if donor_group || by_donor {
            match take(&mut donors, &key) {
                Ok(Some(tag)) => {
                    for r in tag.references() {
                        todo.push_back((r, Some(key.clone()), true));
                    }
                    report.from_donor.push(key);
                    tags.push(tag);
                    continue;
                }
                Ok(None) if donor_group => {
                    let why = format!(
                        "a `{}` comes from a donor map or the shared map, and neither holds it{named}",
                        key.group
                    );
                    report.refused.push((key, why));
                    continue;
                }
                Ok(None) => {}
                Err(e) => {
                    report.refused.push((key, e.to_string()));
                    continue;
                }
            }
        }
        if port_only(key.group) {
            report.removed.push(key);
            continue;
        }
        let mut tag = match src.read(&key) {
            Ok(Some(t)) => t,
            Ok(None) => {
                report.refused.push((key, format!("not in the source{named}")));
                continue;
            }
            Err(e) => {
                report.refused.push((key, e.to_string()));
                continue;
            }
        };
        if let Body::Alias { owner, .. } = &tag.body
            && port_only(owner.group)
        {
            report.removed.push(key);
            continue;
        }
        for k in clear_refs(&mut tag, &port_only) {
            if seen.insert(k.clone()) {
                report.removed.push(k);
            }
        }
        cut_to_retail(&mut tag);
        if key.group == FourCC(*b"ltmp") {
            match raws::lightmap_pages(&tag) {
                Ok(found) => {
                    for (bitmap, pages) in found {
                        lightmaps.entry(bitmap).or_default().merge(pages);
                    }
                }
                Err(e) => {
                    report.refused.push((key, e.to_string()));
                    continue;
                }
            }
        }
        if !in_pc_table(key.group) {
            report
                .refused
                .push((key, format!("group `{}` has no PC form", tag.key.group)));
            continue;
        }
        if key.group == SHAD {
            match templates.refit(&tag, &shared, &mut donors, src) {
                Ok(None) => {}
                Ok(Some((refit, r))) => {
                    // What the refit brought in (the donor's template, the
                    // donor shaders' usual bitmaps) comes from a donor.
                    let own: HashSet<TagKey> = tag.references().into_iter().collect();
                    for k in refit.references().into_iter().filter(|k| !own.contains(k)) {
                        todo.push_back((k, Some(key.clone()), true));
                    }
                    report.refitted.push(r);
                    tag = refit;
                }
                Err(e) => {
                    // Its own template is named in the refusal, not again.
                    for r in tag.references().into_iter().filter(|r| r.group != STEM) {
                        todo.push_back((r, Some(key.clone()), false));
                    }
                    report.refused.push((key, e.to_string()));
                    continue;
                }
            }
        }
        match pc_form(table, &tag, kind, opts.bump_palette.as_ref(), lightmaps.get(&key), src) {
            Ok((pc, res)) => {
                for r in pc.references() {
                    todo.push_back((r, Some(key.clone()), false));
                }
                made.extend(res.into_iter().map(|(r, b)| (r.hash, b)));
                report.converted += 1;
                tags.push(pc);
            }
            Err(e) => {
                for r in tag.references() {
                    todo.push_back((r, Some(key.clone()), false));
                }
                report.refused.push((key, e.to_string()));
            }
        }
    }
    if !report.refused.is_empty() {
        let list: Vec<String> = report
            .refused
            .iter()
            .map(|(k, why)| format!("{k}: {why}"))
            .collect();
        return Err(Error::Invalid(format!(
            "the {kind} export refuses {} tag(s): {}",
            list.len(),
            list.join("; ")
        )));
    }

    let pc_opts = PcOptions {
        kind,
        cache_type: opts.cache_type,
        name: opts.name.clone(),
        scenario: opts.scenario.clone(),
        globals: opts.globals.clone(),
        created: opts.created,
        strings: opts.strings.clone(),
        shared: opts.shared.clone(),
    };
    let mut served = Served {
        src,
        made,
        donors: &mut donors,
    };
    let set = to_pc_set(&mut served, &tags, &pc_opts)?;
    let bytes = set.build()?;
    Ok((bytes, report))
}

/// `key` from the first donor that holds it.
fn take(donors: &mut [PcSource<'_>], key: &TagKey) -> Result<Option<LooseTag>> {
    for d in donors {
        if let Some(t) = d.read(key)? {
            return Ok(Some(t));
        }
    }
    Ok(None)
}

/// The shader group.
const SHAD: FourCC = FourCC(*b"shad");

/// The donors' templates and what their shaders on each usually hold,
/// read once, on the first shader whose template no Vista map at hand
/// holds.
#[derive(Default)]
struct Templates {
    stems: Vec<LooseTag>,
    usual: Option<Usual>,
}

impl Templates {
    /// `shad` (Xbox layout) refitted onto the nearest donor template when
    /// its own is in no donor and not in the shared map; `None` when it
    /// needs no refit, or when there are no donors or the source lacks its
    /// template (the template is then refused by name). An error when no
    /// donor template fits it.
    fn refit(
        &mut self,
        shad: &LooseTag,
        shared: &HashSet<&TagKey>,
        donors: &mut [PcSource<'_>],
        src: &mut dyn TagSource,
    ) -> Result<Option<(LooseTag, Refitted)>> {
        if donors.is_empty() {
            return Ok(None);
        }
        let own = import_shaders::template(shad)?;
        if shared.contains(&own) || take(donors, &own)?.is_some() {
            return Ok(None);
        }
        let Some(xbox_stem) = src.read(&own)? else {
            return Ok(None);
        };
        if self.usual.is_none() {
            let mut seen: HashSet<TagKey> = HashSet::new();
            let mut shaders = Vec::new();
            for d in donors.iter_mut() {
                for k in d.keys() {
                    if (k.group == STEM || k.group == SHAD)
                        && seen.insert(k.clone())
                        && let Some(t) = d.read(&k)?
                    {
                        if k.group == STEM {
                            self.stems.push(t);
                        } else {
                            shaders.push(t);
                        }
                    }
                }
            }
            self.usual = Some(Usual::from_shaders(&shaders));
        }
        let usual = self.usual.as_ref().expect("learned above");
        let onto = import_shaders::nearest_vista_template(&xbox_stem, &self.stems)?.ok_or_else(|| {
            Error::Invalid(format!(
                "{}: its template {own} is in no donor map and not in the shared map, and no donor \
                 template takes any of its slots through a pass of the same `spas`",
                shad.key
            ))
        })?;
        let r = import_shaders::to_vista_shader(shad, &xbox_stem, onto, &mut |k| Ok(usual.learned(k).cloned()))?;
        let refitted = Refitted {
            shader: shad.key.clone(),
            own,
            onto: onto.key.clone(),
            how: r.how,
        };
        Ok(Some((r.tag, refitted)))
    }
}

/// `tag`, Xbox layout, in the PC layout with its resources converted, and
/// the resources the conversion made.
fn pc_form(
    table: &Table,
    tag: &LooseTag,
    kind: PcKind,
    bump_palette: Option<&[u32; 256]>,
    lightmap: Option<&raws::LightmapPages>,
    src: &mut dyn TagSource,
) -> Result<(LooseTag, Vec<(RawRes, Vec<u8>)>)> {
    let conv = convert::to_pc_with(table, tag, kind, &mut |r: &RawRes| src.raw(r).ok())?;
    let res = raws::to_pc_with_palettes(&conv.tag, kind, bump_palette, lightmap, &mut |r: &RawRes| src.raw(r))?;
    Ok((res.tag, res.made))
}

/// Null every reference to a tag of a group `gone` names, as
/// `tags::cache_export` does: a tag reference (its group word before the
/// datum) becomes `ffffffff ffffffff`, a mark and a datum two zero words,
/// a bare datum `ffffffff`. Returns the keys named, without repeats.
fn clear_refs(tag: &mut LooseTag, gone: &dyn Fn(FourCC) -> bool) -> Vec<TagKey> {
    let Body::Tree(t) = &mut tag.body else {
        return Vec::new();
    };
    let mut out: Vec<TagKey> = Vec::new();
    for n in &mut t.nodes {
        let size = n.size.max(1);
        let mut cleared = Vec::new();
        n.fields.retain(|(o, v)| match v {
            Value::Ref(k) if gone(k.group) => {
                cleared.push((*o, k.clone()));
                false
            }
            _ => true,
        });
        for (o, k) in cleared {
            let at = o as usize;
            let before = (o % size >= 4).then(|| word(&n.bytes, at - 4)).flatten();
            let (span, fill) = if before == Some(k.group.as_u32()) {
                (at - 4..at + 4, 0xff)
            } else if before.is_some_and(|w| MARKS.contains(&w)) {
                (at - 4..at + 4, 0)
            } else {
                (at..at + 4, 0xff)
            };
            if let Some(b) = n.bytes.get_mut(span) {
                b.fill(fill);
            }
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    out
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..at + 4)
        .map(|w| u32::from_le_bytes(w.try_into().expect("4 bytes")))
}

/// A root longer than its group's retail root (`retail=` in the
/// definitions) is cut back to it: the engine extension area and its
/// fields go, as the Xbox export cuts a built root.
fn cut_to_retail(tag: &mut LooseTag) {
    let Some(retail) = Defs::builtin().group(tag.key.group).and_then(|d| d.retail) else {
        return;
    };
    let Body::Tree(t) = &mut tag.body else {
        return;
    };
    let Some(root) = t.nodes.first_mut() else {
        return;
    };
    if root.count != 1 || root.size <= retail {
        return;
    }
    root.bytes.truncate(retail as usize);
    root.size = retail;
    root.fields.retain(|(o, v)| o + width(v) <= retail);
}

/// Bytes a field value occupies in its element.
fn width(v: &Value) -> u32 {
    match v {
        Value::Block(_) | Value::Data(_) => 8,
        Value::Ref(_) | Value::String(_) | Value::Raw(_) => 4,
        Value::Bsp => 12,
    }
}

/// The raw resources [`to_pc_set`] reads: those the conversion made (by
/// hash), a donor's, else the source's.
struct Served<'s, 'd> {
    src: &'s mut dyn TagSource,
    made: HashMap<[u8; 32], Vec<u8>>,
    donors: &'s mut [PcSource<'d>],
}

impl TagSource for Served<'_, '_> {
    fn keys(&self) -> Vec<TagKey> {
        Vec::new()
    }

    fn read(&mut self, _: &TagKey) -> Result<Option<LooseTag>> {
        Ok(None)
    }

    fn raw(&mut self, raw: &RawRes) -> Result<Vec<u8>> {
        if let Some(b) = self.made.get(&raw.hash) {
            return Ok(b.clone());
        }
        for d in self.donors.iter_mut() {
            if let Ok(b) = d.raw(raw) {
                return Ok(b);
            }
        }
        self.src.raw(raw)
    }

    fn groups(&self) -> Vec<TagGroup> {
        pc_groups()
    }
}
