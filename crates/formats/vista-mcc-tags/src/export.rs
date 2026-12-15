//! An Xbox-layout tag set exported as a Halo 2 Vista or MCC map
//! ([`to_vista_mcc_map`]).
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
//! [`crate::import_shaders::to_vista_shader`]), or, when no donor template
//! shares a pass with its own, onto the one taking the most roles of its
//! maps ([`Pick::Roles`]). Every approximation (those shaders, plain P8
//! images widened through the scene palette) is listed in
//! [`ExportReport::approximated`]. Every refusal is collected
//! before anything is laid out; then [`crate::lay::to_vista_mcc_set`] and
//! [`vista_mcc_map::build::VistaMccSet::build`].
//!
//! See `docs/formats/map/cache-targets.md`, "Vista and MCC".
use crate::convert::{self, MCSR};
use crate::import_shaders::{self, How, STEM, Usual};
use crate::lay::{VistaMccOptions, vista_mcc_groups, to_vista_mcc_set};
use crate::source::VistaMccSource;
use crate::{Table, raws};
use map::target::is_retail_group;
use map::{CacheType, FourCC, TagGroup, TagId};
use vista_mcc_map::{VistaMccKind, VistaMccMap};
use std::collections::{HashMap, HashSet, VecDeque};
use tags::cache_export::MARKS;
use tags::defs::Defs;
use tags::repo::{Body, Error, LooseTag, RawRes, Result, TagKey, TagSource, Value};
use tags::schema::Schema;

/// Groups taken whole from a donor map: the shader templates and passes
/// (NV2A programs have no Vista/MCC form) and the mouse cursor (Xbox maps have
/// none).
pub const FROM_DONOR: [FourCC; 4] = [FourCC(*b"spas"), FourCC(*b"vrtx"), FourCC(*b"stem"), MCSR];

/// What [`to_vista_mcc_map`] needs besides the tags.
#[derive(Clone, Debug)]
pub struct ExportOptions<'a> {
    /// Which engine's container and layouts.
    pub kind: VistaMccKind,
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
    /// Vista/MCC maps of `kind` whose tags fill [`FROM_DONOR`] groups, by key;
    /// the first that holds a key gives it.
    pub donors: &'a [&'a VistaMccMap],
    /// The target's shared map's tags and their datums: these keys are
    /// not converted and stay shared slots.
    pub shared: Vec<(TagKey, TagId)>,
    /// The game's bump palette (`tags::lighting::scene_palette` of the
    /// Xbox disc's `default.xbe`), which P8 bump images widen through, and
    /// P8 images that are not lightmap pages as an approximation; `None`
    /// refuses both.
    pub bump_palette: Option<[u32; 256]>,
}

/// What [`to_vista_mcc_map`] did.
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
    /// Every tag exported as an approximation, in the order reached, each
    /// with what was approximated: the [`How::Approximated`] shaders of
    /// [`Self::refitted`], and bitmaps with plain P8 images widened
    /// through the scene palette ([`crate::raws::Resources::approximated`]).
    pub approximated: Vec<(TagKey, String)>,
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
    /// How `onto` was picked.
    pub pick: Pick,
}

/// How a refitted shader's donor template was picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The most slots fed through passes of the same `spas`
    /// ([`import_shaders::nearest_vista_template`]).
    Passes,
    /// No donor template shares a pass (or the nearest refused it): the
    /// most roles of the shader's runtime maps its usual slots take
    /// ([`import_shaders::by_role_vista_shader`]); every slot approximated.
    Roles {
        /// Roles of the shader's maps the template takes.
        roles: usize,
        /// Slots no donor shader on the template holds (null or zero).
        unheld: usize,
    },
}

impl Refitted {
    /// What was approximated, for [`ExportReport::approximated`]; `None`
    /// for an exact refit.
    pub fn approximation(&self) -> Option<String> {
        let How::Approximated {
            resolved,
            by_role,
            defaulted,
            dropped_animations,
        } = self.how
        else {
            return None;
        };
        let picked = match self.pick {
            Pick::Passes => "picked by shared passes".to_string(),
            Pick::Roles { roles, unheld } => {
                format!("picked by {roles} roles of its maps, no shared pass; {unheld} slots no donor shader holds")
            }
        };
        Some(format!(
            "shader on {} in place of {} ({picked}): {resolved} slots from its own, {by_role} from its own maps, \
             {defaulted} defaulted to the donors' usual, {dropped_animations} animations dropped",
            self.onto, self.own
        ))
    }
}

/// The closure of `roots` (and the scenario and globals) in `src`, Xbox
/// layout, as an `opts.kind` map file. Fails listing every refusal.
pub fn to_vista_mcc_map(
    src: &mut dyn TagSource,
    roots: &[TagKey],
    opts: &ExportOptions,
) -> Result<(Vec<u8>, ExportReport)> {
    to_vista_mcc_map_with(Table::builtin(), &crate::schema, src, roots, opts)
}

/// [`to_vista_mcc_map`] by `table`, reading donors with `schema`.
pub(crate) fn to_vista_mcc_map_with(
    table: &Table,
    schema: &dyn Fn(VistaMccKind) -> Schema,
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
            donors.push(VistaMccSource::with_schema(d, pc.clone())?);
        }
    }
    let shared: HashSet<&TagKey> = opts.shared.iter().map(|(k, _)| k).collect();
    let table_groups = vista_mcc_groups();
    let in_vista_mcc_table = |g: FourCC| table_groups.iter().any(|t| t.class == g);
    let port_only = |g: FourCC| !is_retail_group(g) && !in_vista_mcc_table(g);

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
        if !in_vista_mcc_table(key.group) {
            report
                .refused
                .push((key, format!("group `{}` has no Vista/MCC form", tag.key.group)));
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
                    if let Some(why) = r.approximation() {
                        report.approximated.push((key.clone(), why));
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
        match vista_mcc_form(table, &tag, kind, opts.bump_palette.as_ref(), lightmaps.get(&key), src) {
            Ok((pc, res, approximated)) => {
                for r in pc.references() {
                    todo.push_back((r, Some(key.clone()), false));
                }
                if !approximated.is_empty() {
                    report.approximated.push((key.clone(), approximated.join("; ")));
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

    let vista_mcc_opts = VistaMccOptions {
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
    let set = to_vista_mcc_set(&mut served, &tags, &vista_mcc_opts)?;
    let bytes = set.build()?;
    Ok((bytes, report))
}

/// `key` from the first donor that holds it.
fn take(donors: &mut [VistaMccSource<'_>], key: &TagKey) -> Result<Option<LooseTag>> {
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
        donors: &mut [VistaMccSource<'_>],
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
        // Through the passes the templates share first.
        let why = match import_shaders::nearest_vista_template(&xbox_stem, &self.stems)? {
            Some(onto) => {
                match import_shaders::to_vista_shader(shad, &xbox_stem, onto, &mut |k| Ok(usual.learned(k).cloned())) {
                    Ok(r) => {
                        let refitted = Refitted {
                            shader: shad.key.clone(),
                            own,
                            onto: onto.key.clone(),
                            how: r.how,
                            pick: Pick::Passes,
                        };
                        return Ok(Some((r.tag, refitted)));
                    }
                    Err(e) => format!("onto {}, the nearest by its passes: {e}", onto.key),
                }
            }
            None => "no donor template takes any of its slots through a pass of the same `spas`".to_string(),
        };
        // Else by the roles of its maps, every slot approximated.
        let fit = import_shaders::by_role_vista_shader(shad, &self.stems, &|k| usual.learned(k).cloned())
            .map_err(|e| Error::Invalid(format!("{}: {why}; by the roles of its maps: {e}", shad.key)))?
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "{}: its template {own} is in no donor map and not in the shared map, and no donor \
                     map holds a template to approximate it on ({why})",
                    shad.key
                ))
            })?;
        let refitted = Refitted {
            shader: shad.key.clone(),
            own,
            onto: fit.onto.key.clone(),
            how: fit.refit.how,
            pick: Pick::Roles {
                roles: fit.roles,
                unheld: fit.unheld,
            },
        };
        Ok(Some((fit.refit.tag, refitted)))
    }
}

/// The Vista/MCC form of a tag ([`vista_mcc_form`]): the tag, the resources the
/// conversion made, and what it approximated.
type VistaMccForm = (LooseTag, Vec<(RawRes, Vec<u8>)>, Vec<String>);

/// `tag`, Xbox layout, in the Vista/MCC layout with its resources converted, the
/// resources the conversion made, and what it approximated
/// ([`raws::Resources::approximated`]).
fn vista_mcc_form(
    table: &Table,
    tag: &LooseTag,
    kind: VistaMccKind,
    bump_palette: Option<&[u32; 256]>,
    lightmap: Option<&raws::LightmapPages>,
    src: &mut dyn TagSource,
) -> Result<VistaMccForm> {
    let conv = convert::to_vista_mcc_with(table, tag, kind, &mut |r: &RawRes| src.raw(r).ok())?;
    let res = raws::to_vista_mcc_with_palettes(&conv.tag, kind, bump_palette, lightmap, &mut |r: &RawRes| src.raw(r))?;
    Ok((res.tag, res.made, res.approximated))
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

/// The raw resources [`to_vista_mcc_set`] reads: those the conversion made (by
/// hash), a donor's, else the source's.
struct Served<'s, 'd> {
    src: &'s mut dyn TagSource,
    made: HashMap<[u8; 32], Vec<u8>>,
    donors: &'s mut [VistaMccSource<'d>],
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
        vista_mcc_groups()
    }
}
