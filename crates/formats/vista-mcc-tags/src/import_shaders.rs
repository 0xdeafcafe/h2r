//! A Vista map's own shader (`shad`) refitted onto the Xbox template
//! (`stem`) of the same name: the part Vista compiled for it (the
//! postprocess, `shad +0x20`) indexes the instance's bitmaps, colours and
//! vectors through the Vista template's bindings, and the Xbox engine reads
//! them through the Xbox template's.
//!
//! [`to_xbox_shader`] tries, in this order:
//!
//! | [`How`] | When | What changes |
//! |---|---|---|
//! | `Copied` | the two templates' postprocesses are equal | the template reference |
//! | `Recoloured` | equal but for the colour bindings' target and lane | colours permuted, colour animations re-targeted |
//! | `Reslotted` | every slot the Xbox template binds is fed by one Vista slot | bitmaps, colours, vectors re-slotted; animations dropped |
//! | `Approximated` | some slots no Vista slot feeds, or no Vista template | as `Reslotted` for the fed slots; the others from what the store's shaders on the template usually hold ([`Usual`]) |
//!
//! A shader none of them fits is an error naming the slots that do not
//! resolve. Bindings pair within the implementations of passes with the
//! same `spas`: bitmaps and vectors by target (both platforms encode them
//! alike), colours by lane in order (Vista's target bits 5-7 are the Xbox
//! lane; its bits 0-4 a D3D constant register).
//!
//! The export runs the same rules the other way ([`to_vista_shader`]):
//! an Xbox shader whose template no Vista map at hand holds goes onto the
//! Vista template [`nearest_vista_template`] picks, learning from the
//! Vista maps' shaders; colours are not re-targeted (no `Recoloured`).
//! When no Vista template shares a pass with it, [`by_role_vista_shader`]
//! runs the no-template rule: the template whose usual slots take the
//! most of the shader's runtime maps by [`Role`], every slot approximated.
//!
//! See `docs/formats/map/vista-import.md`, "Shaders", and
//! `docs/formats/map/cache-targets.md`, "Shaders without a Vista template".
use crate::convert;
use map::FourCC;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::ops::Range;
use tags::repo::{Body, Error, LooseTag, Node, Result, TagKey, TagSource, Tree, Value};

/// The shader template group.
pub const STEM: FourCC = FourCC(*b"stem");
/// The shader group.
const SHAD: FourCC = FourCC(*b"shad");

// `shad` root (shad.txt).
const SHAD_TEMPLATE: u32 = 0;
const SHAD_POSTPROCESS: u32 = 0x20;
/// The runtime properties: one element whose maps [`Role`] names.
const SHAD_RUNTIME: u32 = 0xc;
const RUNTIME: u32 = 0x50;
const SHAD_BITMAP_IMAGES: u32 = 0x2c;
const BITMAP_IMAGE: u32 = 8;
// `shad` postprocess element.
const PP_TEMPLATE: u32 = 0;
const PP_BITMAPS: u32 = 0x4;
const PP_COLOURS: u32 = 0xc;
const PP_VECTORS: u32 = 0x14;
const PP_IMPLEMENTATIONS: u32 = 0x34;
const PP_ANIMATIONS: u32 = 0x54;
const PP_PARAMETER_BITMAPS: u32 = 0x5c;
/// LODs, layers, passes, implementations, properties, property refs,
/// property ranges, animations: the animation tree a re-slotted shader
/// leaves empty.
const PP_ANIMATION_TREE: [u32; 8] = [0x1c, 0x24, 0x2c, 0x34, 0x3c, 0x44, 0x4c, 0x54];
const PP_IMPLEMENTATION: u32 = 0xa;
/// Implementation `+6`: the pixel-constant (colour) animation range.
const PP_COLOUR_ANIMATIONS: u32 = 6;
const ANIMATION: u32 = 4;
const PARAMETER_BITMAP: u32 = 4;
// `stem` root and postprocess (stem.txt).
const STEM_POSTPROCESS: u32 = 0x58;
const ST_LODS: u32 = 0;
const ST_LAYERS: u32 = 8;
const ST_PASSES: u32 = 0x10;
const ST_IMPLEMENTATIONS: u32 = 0x18;
const ST_BINDINGS: u32 = 0x20;
const ST_PASS: u32 = 0xa;
const ST_PASS_SPAS: u32 = 4;
const ST_PASS_IMPLEMENTATIONS: u32 = 8;
const ST_IMPLEMENTATION: u32 = 6;
const BINDING: u32 = 4;

/// How [`to_xbox_shader`] fitted a shader, in order of preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum How {
    /// The templates compile alike: the shader as Vista has it.
    Copied,
    /// The templates differ only in the colour bindings: colours permuted
    /// and colour animations re-targeted to the Xbox registers.
    Recoloured,
    /// Other templates: each slot the Xbox template binds takes the Vista
    /// slot feeding the same pass input; the animations are dropped.
    Reslotted {
        /// Animation entries the Vista shader had.
        dropped_animations: usize,
    },
    /// Some slots the Xbox template binds no Vista slot feeds, or the
    /// Vista template is not at hand: the fed slots as `Reslotted`, the
    /// others from what the store's shaders on the template usually
    /// hold ([`Usual`]). An approximation, reported as one.
    Approximated {
        /// Slots a Vista slot feeds.
        resolved: usize,
        /// Bitmap slots given the shader's runtime map of their role.
        by_role: usize,
        /// Slots given the store's usual bitmap or value.
        defaulted: usize,
        /// Animation entries the Vista shader had.
        dropped_animations: usize,
    },
}

impl How {
    /// The rule's name: `Copied`, `Recoloured`, `Reslotted`, `Approximated`.
    pub fn word(&self) -> &'static str {
        match self {
            How::Copied => "Copied",
            How::Recoloured => "Recoloured",
            How::Reslotted { .. } => "Reslotted",
            How::Approximated { .. } => "Approximated",
        }
    }
}

/// A Vista shader in the Xbox form, and how it was fitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refit {
    /// The `shad`, naming the Xbox template.
    pub tag: LooseTag,
    /// Which rule fitted it.
    pub how: How,
}

/// Vista-only templates and the Xbox template nearest each: Vista's name,
/// the Xbox name.
const NEAREST: [(&str, &str); 2] = [
    // A main-menu shader the Xbox store holds by name names this template
    // on Vista and `tex_bump_env` on Xbox (vista-shaders research,
    // section 2); the Xbox store has no template of the Vista name.
    (
        "shaders\\shader_templates\\opaque\\tex_bump_env_dbl_spec",
        "shaders\\shader_templates\\opaque\\tex_bump_env",
    ),
    // Its passes are `tex_bump`'s with `lightmap_tex_detail_no_alpha` in
    // place of `lightmap_tex_detail`, the other six of the same `spas`
    // (the research probe's `against` mode on `needle`).
    (
        "shaders\\shader_templates\\opaque\\tex_bump_no_alpha",
        "shaders\\shader_templates\\opaque\\tex_bump",
    ),
];

/// The Xbox template nearest `vista_stem`, a template only Vista has;
/// `None` when none is known.
pub fn nearest_template(vista_stem: &TagKey) -> Option<TagKey> {
    if vista_stem.group != STEM {
        return None;
    }
    NEAREST
        .iter()
        .find(|(v, _)| v.eq_ignore_ascii_case(&vista_stem.path))
        .map(|(_, x)| TagKey::new(STEM, *x))
}

/// The template `shad` names (its root reference).
pub fn template(shad: &LooseTag) -> Result<TagKey> {
    let t = tree_of(shad)?;
    match ref_at(&t.nodes[0], SHAD_TEMPLATE + 4) {
        Some(k) if k.group == STEM => Ok(k.clone()),
        Some(k) => Err(bad(&shad.key, format!("its template reference names {k}, not a `stem`"))),
        None => Err(bad(&shad.key, "names no template")),
    }
}

/// `shad`, a Vista shader in the Xbox layout (`convert::to_xbox`), on
/// `xbox_stem`: copied, recoloured, re-slotted or approximated ([`How`])
/// from what it was compiled against, `vista_stem` (the template it
/// names, as a Vista map has it; `None` when no map at hand holds it).
/// `usual` gives what the store's shaders on a template usually hold
/// ([`Usual::of`]), asked only for an approximation. A shader none of the
/// rules fits is an error saying which of the Xbox template's slots do
/// not resolve.
pub fn to_xbox_shader(
    shad: &LooseTag,
    vista_stem: Option<&LooseTag>,
    xbox_stem: &LooseTag,
    usual: &mut dyn FnMut(&TagKey) -> Result<Option<Learned>>,
) -> Result<Refit> {
    refit_with(shad, vista_stem, xbox_stem, usual, Toward::Xbox)
}

/// `shad`, an Xbox shader in the Xbox layout compiled against
/// `xbox_stem` (the template it names), on `vista_stem`, a template a
/// Vista map holds: copied, re-slotted or approximated ([`How`]; colour
/// re-targeting, `Recoloured`, is the import's alone). `usual` gives what
/// the Vista maps' shaders on a template usually hold. The export's refit
/// for a shader whose own template no Vista map at hand holds
/// ([`nearest_vista_template`]); the tag stays in the Xbox layout, naming
/// `vista_stem`, for `convert::to_vista_mcc`.
pub fn to_vista_shader(
    shad: &LooseTag,
    xbox_stem: &LooseTag,
    vista_stem: &LooseTag,
    usual: &mut dyn FnMut(&TagKey) -> Result<Option<Learned>>,
) -> Result<Refit> {
    refit_with(shad, Some(xbox_stem), vista_stem, usual, Toward::Vista)
}

/// Of `candidates` (Vista templates), the one `xbox_stem`'s shaders refit
/// onto best: the most of its bound slots fed through passes of the same
/// `spas`, then the fewest left to approximate, then the longest shared
/// path prefix. A candidate some slot of which two Xbox slots feed, or
/// that no Xbox slot feeds at all, is never nearest; `None` when none is
/// left.
pub fn nearest_vista_template<'c>(xbox_stem: &LooseTag, candidates: &'c [LooseTag]) -> Result<Option<&'c LooseTag>> {
    let source = Template::read(xbox_stem)?;
    let prefix = |k: &TagKey| {
        k.path
            .bytes()
            .zip(xbox_stem.key.path.bytes())
            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
            .count()
    };
    let mut best: Option<((usize, std::cmp::Reverse<usize>, usize), &LooseTag)> = None;
    for c in candidates.iter().filter(|c| c.key.group == STEM) {
        let Ok(target) = Template::read(c) else { continue };
        let map = slot_map(Some(&source), &target, Toward::Vista);
        if !map.twice.is_empty() || map.fed.is_empty() {
            continue;
        }
        let score = (map.fed.len(), std::cmp::Reverse(map.unfed.len()), prefix(&c.key));
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, c));
        }
    }
    Ok(best.map(|(_, c)| c))
}

/// A shader on the template [`by_role_vista_shader`] picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleFit<'c> {
    /// The shader on `onto`, every slot approximated
    /// ([`How::Approximated`] with `resolved` 0).
    pub refit: Refit,
    /// The donor template it is on.
    pub onto: &'c LooseTag,
    /// Roles ([`Role`]) of the shader's own runtime maps that a slot of
    /// `onto` takes.
    pub roles: usize,
    /// Slots `onto` binds that no donor shader on it holds: null bitmaps
    /// and zero values (counted in `defaulted` too).
    pub unheld: usize,
}

/// The import's rule for a shader with no template at hand, run for the
/// export when no donor template shares a pass with `shad`'s own
/// ([`nearest_vista_template`] gives `None`): of `candidates` (Vista
/// templates), the one whose bound bitmap slots usually hold the most
/// roles of which `shad` has a runtime map ([`Role`], [`UsualBitmap::role`]),
/// then the most slots its donor shaders hold, then the most donor
/// shaders, then the longest path prefix shared with `shad`'s own
/// template. Each bitmap slot takes `shad`'s map of the slot's role, else
/// the donor shaders' usual bitmap; each colour and vector the usual
/// value; a slot no donor shader holds a null bitmap or zero. `usual`
/// gives what the donor shaders on a template hold. `None` when no
/// candidate is a readable template.
pub fn by_role_vista_shader<'c>(
    shad: &LooseTag,
    candidates: &'c [LooseTag],
    usual: &dyn Fn(&TagKey) -> Option<Learned>,
) -> Result<Option<RoleFit<'c>>> {
    let own = template(shad)?;
    let runtime = runtime_maps(tree_of(shad)?);
    let prefix = |k: &TagKey| {
        k.path
            .bytes()
            .zip(own.path.bytes())
            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
            .count()
    };
    type Score = (usize, usize, usize, usize);
    let mut best: Option<(Score, &LooseTag, Learned, usize)> = None;
    for c in candidates.iter().filter(|c| c.key.group == STEM) {
        let Ok(t) = Template::read(c) else { continue };
        let bound = t.bound();
        let mut learned = usual(&c.key).unwrap_or_default();
        let mut roles: BTreeSet<Role> = BTreeSet::new();
        let (mut held, mut unheld) = (0, 0);
        for (kind, s) in bound.keys() {
            let s = usize::from(*s);
            let holds = match kind {
                Kind::Bitmap => {
                    if let Some(r) = learned.bitmaps.get(s).and_then(|b| b.role)
                        && runtime[r as usize].is_some()
                    {
                        roles.insert(r);
                    }
                    s < learned.bitmaps.len()
                }
                Kind::Colour => s < learned.colours.len(),
                Kind::Vector => s < learned.vectors.len(),
            };
            if holds {
                held += 1;
            } else {
                unheld += 1;
            }
        }
        let score = (roles.len(), held, learned.shaders, prefix(&c.key));
        if best.as_ref().is_some_and(|(b, ..)| score <= *b) {
            continue;
        }
        // A slot no donor shader holds: a null bitmap, zero values.
        for (kind, s) in bound.keys() {
            let n = usize::from(*s) + 1;
            match kind {
                Kind::Bitmap if learned.bitmaps.len() < n => learned.bitmaps.resize_with(n, || UsualBitmap {
                    bitmap: None,
                    rest: [0; 8],
                    role: None,
                }),
                Kind::Colour if learned.colours.len() < n => learned.colours.resize(n, [0; 4]),
                Kind::Vector if learned.vectors.len() < n => learned.vectors.resize(n, [0; 16]),
                _ => {}
            }
        }
        best = Some((score, c, learned, unheld));
    }
    let Some(((roles, ..), onto, learned, unheld)) = best else {
        return Ok(None);
    };
    let refit = refit_with(shad, None, onto, &mut |_| Ok(Some(learned.clone())), Toward::Vista)?;
    Ok(Some(RoleFit {
        refit,
        onto,
        roles,
        unheld,
    }))
}

/// Which way a refit goes: the platform of the template it fits onto.
/// The other platform's template is the one the shader was compiled for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Toward {
    Xbox,
    Vista,
}

impl Toward {
    /// The platform of the template fitted onto.
    fn target(self) -> &'static str {
        match self {
            Toward::Xbox => "Xbox",
            Toward::Vista => "Vista",
        }
    }

    /// The platform the shader was compiled for.
    fn source(self) -> &'static str {
        match self {
            Toward::Xbox => "Vista",
            Toward::Vista => "Xbox",
        }
    }

    /// Where [`Learned`] comes from: the Xbox store or the donor maps.
    fn store(self) -> &'static str {
        match self {
            Toward::Xbox => "store",
            Toward::Vista => "donor",
        }
    }

    /// The lane of a colour binding of the target's template, then of the
    /// source's.
    #[allow(clippy::type_complexity)]
    fn lanes(self) -> (fn(&Binding) -> Option<u8>, fn(&Binding) -> Option<u8>) {
        match self {
            Toward::Xbox => (xbox_lane, vista_lane),
            Toward::Vista => (vista_lane, xbox_lane),
        }
    }
}

/// `shad`, compiled against `source_stem` (`None`: not at hand), fitted
/// onto `target_stem` ([`to_xbox_shader`], [`to_vista_shader`]).
fn refit_with(
    shad: &LooseTag,
    source_stem: Option<&LooseTag>,
    target_stem: &LooseTag,
    usual: &mut dyn FnMut(&TagKey) -> Result<Option<Learned>>,
    toward: Toward,
) -> Result<Refit> {
    let key = &shad.key;
    let named = template(shad)?;
    if let Some(vs) = source_stem
        && named != vs.key
    {
        return Err(bad(key, format!("names template {named}, not {}", vs.key)));
    }
    if target_stem.key.group != STEM {
        return Err(bad(key, format!("{} is not a template", target_stem.key)));
    }
    let v = source_stem.map(Template::read).transpose()?;
    let x = Template::read(target_stem)?;
    let mut tree = tree_of(shad)?.clone();
    let pp = shad_postprocess(key, &tree)?;
    let refused = |why: String| bad(key, format!("does not refit onto {}: {why}", target_stem.key));
    let mut how = None;
    if let Some(v) = &v {
        if same_subtree(v.tree, v.pp, x.tree, x.pp, 0) {
            how = Some(How::Copied);
        } else if toward == Toward::Xbox
            && let Some((colours, animations)) = recolour(&tree, pp, v, &x)
        {
            set_block(&mut tree, pp, PP_COLOURS, Some(colours));
            if let Some(a) = animations {
                set_block(&mut tree, pp, PP_ANIMATIONS, Some(a));
            }
            how = Some(How::Recoloured);
        }
    }
    let how = match how {
        Some(h) => h,
        None => {
            let map = slot_map(v.as_ref(), &x, toward);
            if !map.twice.is_empty() {
                return Err(refused(unresolved(&map, toward)));
            }
            if map.unfed.is_empty() && v.is_some() {
                How::Reslotted {
                    dropped_animations: reslot(&mut tree, pp, &map, &x, toward).map_err(refused)?,
                }
            } else {
                let why = if v.is_some() {
                    unresolved(&map, toward)
                } else {
                    format!("no {} template at hand", toward.source())
                };
                let learned = usual(&target_stem.key)?.ok_or_else(|| {
                    refused(format!("{why}, and no {} shader on the template to learn from", toward.store()))
                })?;
                approximate(&mut tree, pp, &map, &x, &learned, toward).map_err(|e| refused(format!("{why}; {e}")))?
            }
        }
    };
    retarget(&mut tree, pp, &target_stem.key);
    let (nodes, raws) = convert::compact(std::mem::take(&mut tree.nodes), &tree.raws).map_err(|e| bad(key, e))?;
    tree.nodes = nodes;
    tree.raws = raws;
    Ok(Refit {
        tag: LooseTag {
            key: key.clone(),
            body: Body::Tree(tree),
        },
        how,
    })
}

/// A runtime-properties map (`shad +0x0c`, shad.txt): the role an
/// approximated bitmap slot takes the shader's own map for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// The base map (`+0x00`).
    Base,
    /// The self-illumination map (`+0x08`).
    SelfIllum,
    /// The alpha-test map (`+0x2c`).
    AlphaTest,
    /// The specular map (`+0x34`).
    Specular,
}

impl Role {
    /// Every role, in field order.
    pub const ALL: [Role; 4] = [Role::Base, Role::SelfIllum, Role::AlphaTest, Role::Specular];

    /// Where the map's datum sits in the runtime-properties element.
    fn datum(self) -> u32 {
        match self {
            Role::Base => 0x4,
            Role::SelfIllum => 0xc,
            Role::AlphaTest => 0x30,
            Role::Specular => 0x38,
        }
    }
}

/// The usual content of one bitmap slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsualBitmap {
    /// The most common bitmap (`None`: null).
    pub bitmap: Option<TagKey>,
    /// The most common image and LOD offset bytes with that bitmap.
    pub rest: [u8; 8],
    /// The runtime map the slot equals in most store shaders that have
    /// that map, if any.
    pub role: Option<Role>,
}

/// What the store's shaders on one template usually hold, per slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Learned {
    /// Store shaders on the template.
    pub shaders: usize,
    /// Per bitmap slot.
    pub bitmaps: Vec<UsualBitmap>,
    /// Per colour slot, the most common colour.
    pub colours: Vec<[u8; 4]>,
    /// Per vector slot, the most common vector.
    pub vectors: Vec<[u8; 16]>,
}

/// [`Learned`] per template, from a tag store: each `shad` read once, on
/// the first [`Usual::of`], and kept.
#[derive(Debug, Default)]
pub struct Usual {
    learned: Option<HashMap<TagKey, Learned>>,
}

impl Usual {
    /// Nothing learned yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// What `base`'s shaders on `template` usually hold; `None` when no
    /// shader of `base` names it. Reads every `shad` of `base` on the first
    /// call.
    pub fn of(&mut self, base: &mut dyn TagSource, template: &TagKey) -> Result<Option<&Learned>> {
        if self.learned.is_none() {
            let mut t = Tallies::default();
            for k in base.keys().into_iter().filter(|k| k.group == SHAD) {
                if let Some(tag) = base.read(&k)? {
                    t.add(&tag);
                }
            }
            self.learned = Some(t.finish());
        }
        Ok(self.learned.as_ref().and_then(|m| m.get(template)))
    }

    /// What was learned for `template`, without reading a store; `None`
    /// before the first [`Usual::of`] or when no shader names it.
    pub fn learned(&self, template: &TagKey) -> Option<&Learned> {
        self.learned.as_ref().and_then(|m| m.get(template))
    }

    /// Learned from `shaders` alone.
    pub fn from_shaders<'t>(shaders: impl IntoIterator<Item = &'t LooseTag>) -> Self {
        let mut t = Tallies::default();
        for s in shaders {
            t.add(s);
        }
        Usual {
            learned: Some(t.finish()),
        }
    }
}

/// Counts toward [`Learned`], per template.
#[derive(Default)]
struct Tallies(HashMap<TagKey, Tally>);

#[derive(Default)]
struct Tally {
    shaders: usize,
    bitmaps: Vec<BitmapTally>,
    colours: Vec<BTreeMap<[u8; 4], usize>>,
    vectors: Vec<BTreeMap<[u8; 16], usize>>,
}

#[derive(Default)]
struct BitmapTally {
    values: BTreeMap<Option<TagKey>, BTreeMap<[u8; 8], usize>>,
    /// Per role: shaders with that runtime map, of them the slot equal to it.
    have: [usize; 4],
    equal: [usize; 4],
}

/// The first key of the highest count.
fn most<K: Clone>(m: &BTreeMap<K, usize>) -> Option<K> {
    let mut best: Option<(&K, usize)> = None;
    for (k, n) in m {
        if best.is_none_or(|(_, b)| *n > b) {
            best = Some((k, *n));
        }
    }
    best.map(|(k, _)| k.clone())
}

impl Tallies {
    /// One store shader; a tag with no template or compiled part counts
    /// for nothing.
    fn add(&mut self, tag: &LooseTag) {
        let (Ok(stem), Ok(tree)) = (template(tag), tree_of(tag)) else { return };
        let Ok(pp) = shad_postprocess(&tag.key, tree) else { return };
        let runtime = runtime_maps(tree);
        let t = self.0.entry(stem).or_default();
        t.shaders += 1;
        if let Ok(Some(n)) = array(tree, pp, PP_BITMAPS, 0xc) {
            let keys = bitmap_keys(Some(n));
            if t.bitmaps.len() < keys.len() {
                t.bitmaps.resize_with(keys.len(), Default::default);
            }
            for (s, k) in keys.into_iter().enumerate() {
                let b = &mut t.bitmaps[s];
                let rest: [u8; 8] = n.bytes[s * 0xc + 4..s * 0xc + 0xc].try_into().expect("8 bytes");
                for r in Role::ALL {
                    if let Some(m) = &runtime[r as usize] {
                        b.have[r as usize] += 1;
                        b.equal[r as usize] += usize::from(k.as_ref() == Some(m));
                    }
                }
                *b.values.entry(k).or_default().entry(rest).or_insert(0) += 1;
            }
        }
        if let Ok(Some(n)) = array(tree, pp, PP_COLOURS, 4) {
            tally_values(&mut t.colours, &n.bytes);
        }
        if let Ok(Some(n)) = array(tree, pp, PP_VECTORS, 0x10) {
            tally_values(&mut t.vectors, &n.bytes);
        }
    }

    fn finish(self) -> HashMap<TagKey, Learned> {
        self.0
            .into_iter()
            .map(|(k, t)| {
                let bitmaps = t
                    .bitmaps
                    .iter()
                    .map(|b| {
                        let counts: BTreeMap<Option<TagKey>, usize> =
                            b.values.iter().map(|(k, r)| (k.clone(), r.values().sum())).collect();
                        let bitmap = most(&counts).flatten();
                        let rest = b.values.get(&bitmap).and_then(most).unwrap_or([0; 8]);
                        // The role whose map the slot holds in most shaders
                        // having it, the highest share first.
                        let mut role: Option<(Role, usize, usize)> = None;
                        for r in Role::ALL {
                            let (h, e) = (b.have[r as usize], b.equal[r as usize]);
                            if h > 0 && e * 2 > h && role.is_none_or(|(_, bh, be)| e * bh > be * h) {
                                role = Some((r, h, e));
                            }
                        }
                        UsualBitmap {
                            bitmap,
                            rest,
                            role: role.map(|(r, _, _)| r),
                        }
                    })
                    .collect();
                let learned = Learned {
                    shaders: t.shaders,
                    bitmaps,
                    colours: t.colours.iter().map(|m| most(m).unwrap_or_default()).collect(),
                    vectors: t.vectors.iter().map(|m| most(m).unwrap_or_default()).collect(),
                };
                (k, learned)
            })
            .collect()
    }
}

/// Counts each element of `bytes` (elements of `N` bytes) in its slot.
fn tally_values<const N: usize>(slots: &mut Vec<BTreeMap<[u8; N], usize>>, bytes: &[u8]) {
    let n = bytes.len() / N;
    if slots.len() < n {
        slots.resize_with(n, Default::default);
    }
    for (s, e) in bytes.chunks_exact(N).enumerate() {
        *slots[s].entry(e.try_into().expect("N bytes")).or_insert(0) += 1;
    }
}

/// One template binding: `stem` postprocess bindings element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Binding {
    target: u16,
    lane: u8,
    source: u8,
}

/// A binding kind: which instance array its source indexes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Kind {
    Bitmap,
    Colour,
    Vector,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Bitmap, Kind::Colour, Kind::Vector];

    fn word(self) -> &'static str {
        match self {
            Kind::Bitmap => "bitmap",
            Kind::Colour => "colour",
            Kind::Vector => "vector",
        }
    }

    /// The instance array: its offset in the postprocess and element size.
    fn array(self) -> (u32, u32) {
        match self {
            Kind::Bitmap => (PP_BITMAPS, 0xc),
            Kind::Colour => (PP_COLOURS, 4),
            Kind::Vector => (PP_VECTORS, 0x10),
        }
    }
}

/// One template implementation: its bindings by kind (bitmap, colour,
/// vector), each with its index in the bindings block.
#[derive(Clone, Debug, Default)]
struct Implementation {
    of: [Vec<(usize, Binding)>; 3],
}

impl Implementation {
    fn of(&self, kind: Kind) -> &[(usize, Binding)] {
        &self.of[kind as usize]
    }
}

/// One template pass: its `spas` and implementations.
#[derive(Clone, Debug)]
struct Pass {
    spas: Option<TagKey>,
    implementations: Range<usize>,
}

/// A template's compiled part, decoded.
struct Template<'a> {
    tree: &'a Tree,
    pp: u32,
    passes: Vec<Pass>,
    implementations: Vec<Implementation>,
    bindings: Vec<Binding>,
}

impl<'a> Template<'a> {
    fn read(stem: &'a LooseTag) -> Result<Template<'a>> {
        let key = &stem.key;
        let tree = tree_of(stem)?;
        let pp = one_element(tree, 0, STEM_POSTPROCESS)
            .ok_or_else(|| bad(key, "the template has no compiled part (postprocess)"))?;
        let bad_tree = |what: String| bad(key, format!("the template's postprocess is malformed: {what}"));
        let bindings: Vec<Binding> = match array(tree, pp, ST_BINDINGS, BINDING).map_err(bad_tree)? {
            Some(n) => n
                .bytes
                .chunks_exact(BINDING as usize)
                .map(|b| Binding {
                    target: u16::from_le_bytes([b[0], b[1]]),
                    lane: b[2],
                    source: b[3],
                })
                .collect(),
            None => Vec::new(),
        };
        let mut implementations = Vec::new();
        if let Some(n) = array(tree, pp, ST_IMPLEMENTATIONS, ST_IMPLEMENTATION).map_err(bad_tree)? {
            for (i, e) in n.bytes.chunks_exact(ST_IMPLEMENTATION as usize).enumerate() {
                let mut imp = Implementation::default();
                for kind in Kind::ALL {
                    let at = kind as usize * 2;
                    let r = range(u16::from_le_bytes([e[at], e[at + 1]]));
                    if r.end > bindings.len() {
                        return Err(bad_tree(format!(
                            "implementation {i} names {} bindings {r:?} of {}",
                            kind.word(),
                            bindings.len()
                        )));
                    }
                    imp.of[kind as usize] = r.map(|j| (j, bindings[j])).collect();
                }
                implementations.push(imp);
            }
        }
        let mut passes = Vec::new();
        if let Some(n) = array(tree, pp, ST_PASSES, ST_PASS).map_err(bad_tree)? {
            for i in 0..n.count {
                let at = (i * ST_PASS) as usize;
                let r = range(u16_at(&n.bytes, at + ST_PASS_IMPLEMENTATIONS as usize));
                if r.end > implementations.len() {
                    return Err(bad_tree(format!(
                        "pass {i} names implementations {r:?} of {}",
                        implementations.len()
                    )));
                }
                passes.push(Pass {
                    spas: ref_at(n, i * ST_PASS + ST_PASS_SPAS).cloned(),
                    implementations: r,
                });
            }
        }
        Ok(Template {
            tree,
            pp,
            passes,
            implementations,
            bindings,
        })
    }

    /// The child node of the postprocess block at `at`.
    fn block(&self, at: u32) -> Option<u32> {
        block(self.tree, self.pp, at)
    }

    /// Every slot of each kind the template binds, with a pass binding it.
    fn bound(&self) -> BTreeMap<(Kind, u8), Option<TagKey>> {
        let mut out = BTreeMap::new();
        for p in &self.passes {
            for imp in &self.implementations[p.implementations.clone()] {
                for kind in Kind::ALL {
                    for (_, b) in imp.of(kind) {
                        out.entry((kind, b.source)).or_insert_with(|| p.spas.clone());
                    }
                }
            }
        }
        // A binding of an implementation no pass names is bound all the same.
        for imp in &self.implementations {
            for kind in Kind::ALL {
                for (_, b) in imp.of(kind) {
                    out.entry((kind, b.source)).or_insert(None);
                }
            }
        }
        out
    }
}

/// The lane of a Vista colour binding: target bits 5-7 (0x40, 0x60, 0x80
/// pair with Xbox lanes 2, 3, 4 on every same-named template pair the
/// research compared); `None` for a target past a byte.
fn vista_lane(b: &Binding) -> Option<u8> {
    (b.target < 0x100).then_some((b.target >> 5) as u8)
}

/// The lane of an Xbox colour binding: its lane byte.
fn xbox_lane(b: &Binding) -> Option<u8> {
    Some(b.lane)
}

/// Colour bindings of one implementation paired, the target template's
/// `x` with the source's `v`: by lane, in order, each side's lane read as
/// its platform encodes it (`toward`). `(source index, target index)`
/// into the slices, and whether every binding of both found a partner.
fn pair_colours(x: &[(usize, Binding)], v: &[(usize, Binding)], toward: Toward) -> (Vec<(usize, usize)>, bool) {
    let (x_lane, v_lane) = toward.lanes();
    let mut xs: BTreeMap<Option<u8>, Vec<usize>> = BTreeMap::new();
    let mut vs: BTreeMap<Option<u8>, Vec<usize>> = BTreeMap::new();
    for (i, (_, b)) in x.iter().enumerate() {
        xs.entry(x_lane(b)).or_default().push(i);
    }
    for (i, (_, b)) in v.iter().enumerate() {
        vs.entry(v_lane(b)).or_default().push(i);
    }
    let mut out = Vec::new();
    let mut whole = !vs.contains_key(&None) && !xs.contains_key(&None);
    for (lane, xl) in xs.iter().filter(|(l, _)| l.is_some()) {
        let vl = vs.get(lane).map(Vec::as_slice).unwrap_or_default();
        whole &= vl.len() == xl.len();
        out.extend(vl.iter().zip(xl).map(|(v, x)| (*v, *x)));
    }
    whole &= vs.keys().all(|l| xs.contains_key(l));
    (out, whole)
}

/// Bitmap or vector bindings of one implementation paired by target, the
/// n-th of a target with the n-th: `(Vista source, Xbox source)`.
fn pair_by_target(x: &[(usize, Binding)], v: &[(usize, Binding)]) -> Vec<(u8, u8)> {
    let mut vs: BTreeMap<u16, Vec<u8>> = BTreeMap::new();
    for (_, b) in v {
        vs.entry(b.target).or_default().push(b.source);
    }
    let mut seen: HashMap<u16, usize> = HashMap::new();
    let mut out = Vec::new();
    for (_, b) in x {
        let n = seen.entry(b.target).or_insert(0);
        if let Some(s) = vs.get(&b.target).and_then(|l| l.get(*n)) {
            out.push((*s, b.source));
        }
        *n += 1;
    }
    out
}

/// Rank 3: the templates differ only in their colour bindings. The new
/// colours node and, when the shader animates colours, the new
/// animations node; `None` when the rule does not fit.
fn recolour(tree: &Tree, pp: u32, v: &Template, x: &Template) -> Option<(Node, Option<Node>)> {
    for at in [ST_LODS, ST_LAYERS, ST_PASSES, ST_IMPLEMENTATIONS] {
        match (v.block(at), x.block(at)) {
            (None, None) => {}
            (Some(a), Some(b)) if same_subtree(v.tree, a, x.tree, b, 0) => {}
            _ => return None,
        }
    }
    if v.bindings.len() != x.bindings.len() || v.implementations.len() != x.implementations.len() {
        return None;
    }
    let colour: BTreeSet<usize> = x
        .implementations
        .iter()
        .flat_map(|i| i.of(Kind::Colour).iter().map(|(j, _)| *j))
        .collect();
    let others_equal = (0..x.bindings.len()).all(|j| colour.contains(&j) || v.bindings[j] == x.bindings[j]);
    if !others_equal {
        return None;
    }
    // Per implementation, Vista colour binding index → Xbox binding.
    let mut pairs: Vec<HashMap<usize, Binding>> = Vec::new();
    let mut slots: BTreeMap<u8, u8> = BTreeMap::new();
    for (vi, xi) in v.implementations.iter().zip(&x.implementations) {
        let (vc, xc) = (vi.of(Kind::Colour), xi.of(Kind::Colour));
        let (p, whole) = pair_colours(xc, vc, Toward::Xbox);
        if !whole {
            return None;
        }
        let mut m = HashMap::new();
        for (a, b) in p {
            let (vs, xs) = (vc[a].1.source, xc[b].1.source);
            if *slots.entry(xs).or_insert(vs) != vs {
                return None;
            }
            m.insert(a, xc[b].1);
        }
        pairs.push(m);
    }
    // The colours, permuted.
    let old = array(tree, pp, PP_COLOURS, 4).ok()?;
    let old_bytes = old.map(|n| n.bytes.as_slice()).unwrap_or_default();
    let have = old_bytes.len() / 4;
    let need = slots.keys().next_back().map_or(0, |s| usize::from(*s) + 1);
    let mut bytes = old_bytes.to_vec();
    bytes.resize(have.max(need) * 4, 0);
    for (xs, vs) in &slots {
        let (xs, vs) = (usize::from(*xs), usize::from(*vs));
        if vs >= have {
            return None;
        }
        bytes[xs * 4..xs * 4 + 4].copy_from_slice(&old_bytes[vs * 4..vs * 4 + 4]);
    }
    let colours = Node {
        count: (bytes.len() / 4) as u32,
        bytes,
        size: 4,
        align: old.map_or(4, |n| n.align),
        fields: Vec::new(),
    };
    // Colour animations: a Vista entry's target is its binding's target;
    // the Xbox entry's target, first and second parameter are the paired
    // binding's target low byte, high byte and lane.
    let Some(anims) = array(tree, pp, PP_ANIMATIONS, ANIMATION).ok()? else {
        return Some((colours, None));
    };
    let imps = array(tree, pp, PP_IMPLEMENTATIONS, PP_IMPLEMENTATION).ok()?;
    let mut out = anims.clone();
    let mut done: HashMap<usize, [u8; 3]> = HashMap::new();
    if let Some(imps) = imps {
        for k in 0..imps.count as usize {
            let r = range(u16_at(&imps.bytes, k * PP_IMPLEMENTATION as usize + PP_COLOUR_ANIMATIONS as usize));
            for j in r {
                if j >= anims.count as usize {
                    return None;
                }
                let target = u16::from(anims.bytes[j * 4]);
                let vc = v.implementations.get(k)?.of(Kind::Colour);
                let a = vc.iter().position(|(_, b)| b.target == target)?;
                let b = pairs[k].get(&a)?;
                let new = [b.target as u8, (b.target >> 8) as u8, b.lane];
                if *done.entry(j).or_insert(new) != new {
                    return None;
                }
                out.bytes[j * 4..j * 4 + 3].copy_from_slice(&new);
            }
        }
    }
    Some((colours, Some(out)))
}

/// What fills one slot of a rebuilt array.
#[derive(Clone, Debug, PartialEq)]
enum Fill {
    /// The Vista shader's slot of this index.
    Vista(u8),
    /// A bitmap, and the element's image and LOD offset bytes.
    Bitmap(Option<TagKey>, [u8; 8]),
    /// A colour's or vector's bytes.
    Bytes(Vec<u8>),
}

/// Which Vista slot feeds each slot the Xbox template binds, through the
/// passes both templates have: the fed slots, the slots none feeds (with
/// a pass binding each), and the slots two Vista slots feed.
struct SlotMap {
    fed: BTreeMap<(Kind, u8), u8>,
    unfed: Vec<((Kind, u8), Option<TagKey>)>,
    twice: Vec<String>,
}

fn by(pass: &Option<TagKey>) -> String {
    pass.as_ref().map(|p| format!(" ({})", p.path)).unwrap_or_default()
}

/// The [`SlotMap`] of `x` from `v`; with no Vista template every bound
/// slot is unfed.
fn slot_map(v: Option<&Template>, x: &Template, toward: Toward) -> SlotMap {
    let mut votes: BTreeMap<(Kind, u8), BTreeSet<u8>> = BTreeMap::new();
    for xp in &x.passes {
        let Some(v) = v else { break };
        for vp in v.passes.iter().filter(|vp| xp.spas.is_some() && vp.spas == xp.spas) {
            for (xk, vk) in xp.implementations.clone().zip(vp.implementations.clone()) {
                let (xi, vi) = (&x.implementations[xk], &v.implementations[vk]);
                for kind in [Kind::Bitmap, Kind::Vector] {
                    for (vs, xs) in pair_by_target(xi.of(kind), vi.of(kind)) {
                        votes.entry((kind, xs)).or_default().insert(vs);
                    }
                }
                let (xc, vc) = (xi.of(Kind::Colour), vi.of(Kind::Colour));
                for (a, b) in pair_colours(xc, vc, toward).0 {
                    votes.entry((Kind::Colour, xc[b].1.source)).or_default().insert(vc[a].1.source);
                }
            }
        }
    }
    let mut out = SlotMap {
        fed: BTreeMap::new(),
        unfed: Vec::new(),
        twice: Vec::new(),
    };
    for ((kind, xs), pass) in x.bound() {
        match votes.get(&(kind, xs)).map(|s| s.iter().copied().collect::<Vec<_>>()) {
            Some(s) if s.len() == 1 => {
                out.fed.insert((kind, xs), s[0]);
            }
            Some(s) if s.len() > 1 => out.twice.push(format!("{} {xs} from {s:?}{}", kind.word(), by(&pass))),
            _ => out.unfed.push(((kind, xs), pass)),
        }
    }
    out
}

/// Rank 4: each slot the Xbox template binds takes the Vista slot feeding
/// the same input of a pass both templates have. The animation entries
/// dropped, or why the rule does not fit (the unfed slots when every
/// other slot resolves).
fn reslot(tree: &mut Tree, pp: u32, map: &SlotMap, x: &Template, toward: Toward) -> std::result::Result<usize, String> {
    let fills: BTreeMap<(Kind, u8), Fill> = map.fed.iter().map(|(k, vs)| (*k, Fill::Vista(*vs))).collect();
    rebuild(tree, pp, x, &fills, toward)
}

/// The reason a [`SlotMap`] does not resolve.
fn unresolved(map: &SlotMap, toward: Toward) -> String {
    let mut why = String::new();
    if !map.unfed.is_empty() {
        let list: Vec<String> = map
            .unfed
            .iter()
            .map(|((kind, xs), pass)| format!("{} {xs}{}", kind.word(), by(pass)))
            .collect();
        let _ = write!(why, "{} slots no {} binding feeds: {}", toward.target(), toward.source(), list.join(", "));
    }
    if !map.twice.is_empty() {
        if !why.is_empty() {
            why.push_str("; ");
        }
        let _ = write!(why, "{} slots fed by two {} slots: {}", toward.target(), toward.source(), map.twice.join(", "));
    }
    why
}

/// Rules 4b and 5: every slot the [`SlotMap`] resolves as [`reslot`]
/// takes it; each unfed bitmap slot takes the shader's runtime map of the
/// slot's role ([`Learned`]) when it has one, else the usual bitmap; each
/// unfed colour or vector the usual value. The [`How::Approximated`].
fn approximate(
    tree: &mut Tree,
    pp: u32,
    map: &SlotMap,
    x: &Template,
    learned: &Learned,
    toward: Toward,
) -> std::result::Result<How, String> {
    let runtime = runtime_maps(tree);
    let mut fills: BTreeMap<(Kind, u8), Fill> = map.fed.iter().map(|(k, vs)| (*k, Fill::Vista(*vs))).collect();
    let (mut by_role, mut defaulted) = (0, 0);
    let mut none = Vec::new();
    for ((kind, xs), _) in &map.unfed {
        let s = usize::from(*xs);
        let fill = match kind {
            Kind::Bitmap => learned.bitmaps.get(s).map(|b| {
                match b.role.and_then(|r| runtime[r as usize].clone()) {
                    Some(k) => {
                        by_role += 1;
                        Fill::Bitmap(Some(k), [0; 8])
                    }
                    None => {
                        defaulted += 1;
                        Fill::Bitmap(b.bitmap.clone(), b.rest)
                    }
                }
            }),
            Kind::Colour => learned.colours.get(s).map(|c| {
                defaulted += 1;
                Fill::Bytes(c.to_vec())
            }),
            Kind::Vector => learned.vectors.get(s).map(|c| {
                defaulted += 1;
                Fill::Bytes(c.to_vec())
            }),
        };
        match fill {
            Some(f) => {
                fills.insert((*kind, *xs), f);
            }
            None => none.push(format!("{} {xs}", kind.word())),
        }
    }
    if !none.is_empty() {
        return Err(format!("slots no {} shader on the template holds: {}", toward.store(), none.join(", ")));
    }
    let dropped = rebuild(tree, pp, x, &fills, toward)?;
    Ok(How::Approximated {
        resolved: map.fed.len(),
        by_role,
        defaulted,
        dropped_animations: dropped,
    })
}

/// The shader's runtime-properties maps by [`Role`].
fn runtime_maps(tree: &Tree) -> [Option<TagKey>; 4] {
    let mut out: [Option<TagKey>; 4] = Default::default();
    if let Ok(Some(n)) = array(tree, 0, SHAD_RUNTIME, RUNTIME) {
        for r in Role::ALL {
            out[r as usize] = ref_at(n, r.datum()).cloned();
        }
    }
    out
}

/// The shader's arrays rebuilt from `fills` for the slots `x` binds (a
/// slot no binding reads: null bitmap, zero values); the animation tree
/// left empty, the parameter bitmaps re-indexed, the predicted bitmaps
/// rebuilt. The animation entries dropped.
fn rebuild(
    tree: &mut Tree,
    pp: u32,
    x: &Template,
    fills: &BTreeMap<(Kind, u8), Fill>,
    toward: Toward,
) -> std::result::Result<usize, String> {
    let bound = x.bound();
    let mut past = Vec::new();
    let mut new: Vec<(Kind, Node)> = Vec::new();
    for kind in Kind::ALL {
        let (at, size) = kind.array();
        let old = array(tree, pp, at, size).map_err(|e| format!("malformed: the shader's {} array: {e}", kind.word()))?;
        let have = old.map_or(0, |n| n.count);
        let need = bound
            .keys()
            .filter(|(k, _)| *k == kind)
            .map(|(_, s)| u32::from(*s) + 1)
            .max()
            .unwrap_or(0);
        let mut node = Node {
            bytes: vec![0; (need * size) as usize],
            count: need,
            size,
            align: old.map_or(4, |n| n.align),
            fields: Vec::new(),
        };
        for xs in 0..need {
            let to = xs * size;
            let slot = &mut node.bytes[to as usize..(to + size) as usize];
            match fills.get(&(kind, xs as u8)) {
                Some(Fill::Vista(vs)) if u32::from(*vs) < have => {
                    let old = old.expect("a slot of a held array");
                    let from = u32::from(*vs) * size;
                    slot.copy_from_slice(&old.bytes[from as usize..(from + size) as usize]);
                    for (o, val) in &old.fields {
                        if (from..from + size).contains(o) {
                            node.fields.push((to + (o - from), val.clone()));
                        }
                    }
                }
                Some(Fill::Vista(vs)) => past.push(format!("{} {vs} of {have}", kind.word())),
                Some(Fill::Bitmap(k, rest)) => {
                    slot[4..12].copy_from_slice(rest);
                    match k {
                        Some(k) => node.fields.push((to, Value::Ref(k.clone()))),
                        None => slot[..4].fill(0xff),
                    }
                }
                Some(Fill::Bytes(b)) => slot.copy_from_slice(b),
                None if kind == Kind::Bitmap => slot[..4].fill(0xff),
                None => {}
            }
        }
        new.push((kind, node));
    }
    if !past.is_empty() {
        return Err(format!("{} slots past the shader's arrays: {}", toward.source(), past.join(", ")));
    }
    let old_bitmaps: Vec<Option<TagKey>> = bitmap_keys(array(tree, pp, PP_BITMAPS, 0xc).ok().flatten());
    let new_bitmaps: Vec<Option<TagKey>> = bitmap_keys(new.iter().find(|(k, _)| *k == Kind::Bitmap).map(|(_, n)| n));
    let dropped = array(tree, pp, PP_ANIMATIONS, ANIMATION)
        .ok()
        .flatten()
        .map_or(0, |n| n.count as usize);
    // The root parameter mirrors index the bitmap holding their datum.
    let params = array(tree, pp, PP_PARAMETER_BITMAPS, PARAMETER_BITMAP).ok().flatten().cloned();
    for (kind, node) in new {
        set_block(tree, pp, kind.array().0, Some(node));
    }
    for at in PP_ANIMATION_TREE {
        set_block(tree, pp, at, None);
    }
    if let Some(mut p) = params {
        for e in p.bytes.chunks_exact_mut(PARAMETER_BITMAP as usize) {
            let i = i16::from_le_bytes([e[0], e[1]]);
            let k = usize::try_from(i).ok().and_then(|i| old_bitmaps.get(i).cloned().flatten());
            let at = k
                .and_then(|k| new_bitmaps.iter().position(|n| n.as_ref() == Some(&k)))
                .map_or(-1, |p| p as i16);
            e[0..2].copy_from_slice(&at.to_le_bytes());
            e[2..4].copy_from_slice(&(-1i16).to_le_bytes());
        }
        set_block(tree, pp, PP_PARAMETER_BITMAPS, Some(p));
    }
    // The predicted resources: one entry per bound bitmap, numbering
    // repeats of a bitmap.
    let mut images = Node {
        bytes: Vec::new(),
        count: 0,
        size: BITMAP_IMAGE,
        align: 4,
        fields: Vec::new(),
    };
    let mut seen: HashMap<&TagKey, u16> = HashMap::new();
    for k in new_bitmaps.iter().flatten() {
        let n = seen.entry(k).or_insert(0);
        let at = images.bytes.len() as u32;
        images.bytes.extend_from_slice(&0u16.to_le_bytes());
        images.bytes.extend_from_slice(&n.to_le_bytes());
        images.bytes.extend_from_slice(&[0; 4]);
        images.fields.push((at + 4, Value::Ref(k.clone())));
        images.count += 1;
        *n += 1;
    }
    set_block(tree, 0, SHAD_BITMAP_IMAGES, Some(images));
    Ok(dropped)
}

/// Each bitmap slot's bitmap.
fn bitmap_keys(node: Option<&Node>) -> Vec<Option<TagKey>> {
    let Some(n) = node else { return Vec::new() };
    (0..n.count).map(|i| ref_at(n, i * 0xc).cloned()).collect()
}

/// The shader names `stem` from its root and its postprocess.
fn retarget(tree: &mut Tree, pp: u32, stem: &TagKey) {
    let root = &mut tree.nodes[0];
    root.bytes[SHAD_TEMPLATE as usize..SHAD_TEMPLATE as usize + 4].copy_from_slice(&stem.group.as_u32().to_le_bytes());
    set_field(root, SHAD_TEMPLATE + 4, Value::Ref(stem.clone()));
    set_field(&mut tree.nodes[pp as usize], PP_TEMPLATE, Value::Ref(stem.clone()));
}

/// The shader's postprocess node: exactly one element.
fn shad_postprocess(key: &TagKey, tree: &Tree) -> Result<u32> {
    let root = &tree.nodes[0];
    if root.bytes.len() < 0x54 {
        return Err(bad(key, format!("a root of {:#x} bytes, not the Xbox `shad`'s 0x54", root.bytes.len())));
    }
    let pp = block(tree, 0, SHAD_POSTPROCESS).ok_or_else(|| bad(key, "has no compiled part (postprocess)"))?;
    let n = &tree.nodes[pp as usize];
    if n.count != 1 || n.size != 0x7c || n.bytes.len() != 0x7c {
        return Err(bad(
            key,
            format!("a postprocess of {} elements of {:#x} bytes, not one of 0x7c", n.count, n.size),
        ));
    }
    Ok(pp)
}

fn tree_of(tag: &LooseTag) -> Result<&Tree> {
    match &tag.body {
        Body::Tree(t) if !t.nodes.is_empty() => Ok(t),
        Body::Tree(_) => Err(bad(&tag.key, "an empty tree")),
        Body::Alias { owner, .. } => Err(bad(&tag.key, format!("an alias of {owner}, not a tree"))),
    }
}

/// The child node of the block field at `at` of `node`.
fn block(tree: &Tree, node: u32, at: u32) -> Option<u32> {
    tree.nodes.get(node as usize)?.fields.iter().find_map(|(o, v)| match v {
        Value::Block(c) if *o == at && (*c as usize) < tree.nodes.len() => Some(*c),
        _ => None,
    })
}

/// The block at `at` of `node` with elements of `size` bytes; `None` when
/// empty.
fn array(tree: &Tree, node: u32, at: u32, size: u32) -> std::result::Result<Option<&Node>, String> {
    let Some(c) = block(tree, node, at) else {
        return Ok(None);
    };
    let n = &tree.nodes[c as usize];
    if n.size != size || n.bytes.len() != (n.count * size) as usize {
        return Err(format!(
            "block {at:#x}: {} elements of {:#x} bytes in {:#x} bytes, elements of {size:#x} expected",
            n.count,
            n.size,
            n.bytes.len()
        ));
    }
    Ok(Some(n))
}

/// The block at `at` of `node` when it holds exactly one element.
fn one_element(tree: &Tree, node: u32, at: u32) -> Option<u32> {
    block(tree, node, at).filter(|c| tree.nodes[*c as usize].count == 1)
}

/// The key of the reference or datum at byte `at` of `node`.
fn ref_at(node: &Node, at: u32) -> Option<&TagKey> {
    node.fields.iter().find_map(|(o, v)| match v {
        Value::Ref(k) if *o == at => Some(k),
        _ => None,
    })
}

/// `value` at byte `at` of `node`, its bytes zero, over any field there.
fn set_field(node: &mut Node, at: u32, value: Value) {
    node.bytes[at as usize..at as usize + 4].fill(0);
    node.fields.retain(|(o, _)| *o != at);
    node.fields.push((at, value));
    node.fields.sort_by_key(|f| f.0);
}

/// The block at `at` of `parent` made `child` (a new node: the old one may
/// be shared), or empty. The old child is left for `compact`.
fn set_block(tree: &mut Tree, parent: u32, at: u32, child: Option<Node>) {
    let at_u = at as usize;
    let count = child.as_ref().map_or(0, |c| c.count);
    let index = tree.nodes.len() as u32;
    if let Some(c) = child.filter(|c| c.count > 0) {
        tree.nodes.push(c);
    }
    let p = &mut tree.nodes[parent as usize];
    p.fields.retain(|(o, _)| *o != at);
    p.bytes[at_u..at_u + 4].copy_from_slice(&count.to_le_bytes());
    p.bytes[at_u + 4..at_u + 8].fill(0);
    if count > 0 {
        p.fields.push((at, Value::Block(index)));
        p.fields.sort_by_key(|f| f.0);
    }
}

/// Whether the subtrees at `a` of `ta` and `b` of `tb` are equal:
/// bytes, counts and fields, references by key.
fn same_subtree(ta: &Tree, a: u32, tb: &Tree, b: u32, depth: u32) -> bool {
    let (Some(x), Some(y)) = (ta.nodes.get(a as usize), tb.nodes.get(b as usize)) else {
        return false;
    };
    if depth > 32 || x.bytes != y.bytes || x.count != y.count || x.size != y.size || x.fields.len() != y.fields.len() {
        return false;
    }
    x.fields.iter().zip(&y.fields).all(|((oa, va), (ob, vb))| {
        oa == ob
            && match (va, vb) {
                (Value::Block(c), Value::Block(d)) | (Value::Data(c), Value::Data(d)) => {
                    same_subtree(ta, *c, tb, *d, depth + 1)
                }
                (Value::Raw(r), Value::Raw(s)) => ta.raws.get(*r as usize) == tb.raws.get(*s as usize),
                _ => va == vb,
            }
    })
}

/// The engine's packed range: first element in the low 9 bits, count in
/// the high 7.
fn range(v: u16) -> Range<usize> {
    let start = usize::from(v & 0x1ff);
    start..start + usize::from(v >> 9)
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn bad(key: &TagKey, what: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("{key}: {what}"))
}
