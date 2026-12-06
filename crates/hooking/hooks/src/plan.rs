//! From declarations to chains: order, conflicts, missing points.
//!
//! **Order.** At one address each kind is sorted outermost first by
//! [`Order`](crate::Order) (`First`, `Default`, `Last`), then by declared
//! `after_feature`, then by feature id. `before` hooks and observers run in
//! that order; `after` hooks run in reverse (the outermost `after` last),
//! so a feature that wraps another wraps it on both sides.
//!
//! **Conflicts** (all reported, none resolved by guessing):
//! two implementations at one address; two `before` or two `after` hooks
//! of different features at one address with nothing ordering them; an
//! `after_feature` cycle; a `before` on an opaque point; two point names
//! for one address; two features with one id; hooked points that need a
//! return shadow when the guest arena has no room left for one.
//!
//! **Missing points.** [`ImageAddrs`] maps a point to this image's address
//! or to nothing. A missing point drops an optional hook (point class
//! `Optional`, or the hook marked so) with a note, and turns any other
//! hook's feature off with the reason.

use std::collections::{BTreeMap, BTreeSet};

use guest_layout::points::{Class, Point};

use crate::arena::{self, Arena};
use crate::{Alloc, GuestMapping, Hook, Kind, Manifest};

/// Where a point is in the running image.
pub trait ImageAddrs {
    fn resolve(&self, point: &Point) -> Option<u32>;
}

/// The base (1.0) image: every point at its base address.
pub struct Base;

impl ImageAddrs for Base {
    fn resolve(&self, point: &Point) -> Option<u32> {
        Some(point.base)
    }
}

/// Points at addresses given by name; unnamed points are missing. For
/// tests on synthetic guests (and, later, a title update's map).
#[derive(Clone, Debug, Default)]
pub struct Remap(pub BTreeMap<&'static str, u32>);

impl Remap {
    pub fn new(pairs: &[(&'static Point, u32)]) -> Self {
        Remap(pairs.iter().map(|(p, a)| (p.name, *a)).collect())
    }
}

impl ImageAddrs for Remap {
    fn resolve(&self, point: &Point) -> Option<u32> {
        self.0.get(point.name).copied()
    }
}

/// A feature in the plan, and why it is off when it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureState {
    pub id: &'static str,
    pub title: &'static str,
    pub off: Option<String>,
    pub presentation_only: bool,
    /// [`Manifest::always_on`]: how the game works, so a point it cannot
    /// install refuses the plan instead of turning it off.
    pub always_on: bool,
}

impl FeatureState {
    pub(crate) fn new(m: &Manifest, off: Option<String>) -> Self {
        FeatureState {
            id: m.id,
            title: m.title,
            off,
            presentation_only: m.presentation_only,
            always_on: m.always_on,
        }
    }
}

/// A plan refused, naming the parties and the point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conflict {
    TwoImplementations {
        point: &'static str,
        addr: u32,
        a: &'static str,
        b: &'static str,
    },
    Unordered {
        point: &'static str,
        addr: u32,
        kind: Kind,
        a: &'static str,
        b: &'static str,
    },
    Cycle {
        point: &'static str,
        addr: u32,
        features: Vec<&'static str>,
    },
    BeforeOnOpaque {
        point: &'static str,
        feature: &'static str,
    },
    TwoNames {
        addr: u32,
        a: &'static str,
        b: &'static str,
    },
    DuplicateFeature(&'static str),
    /// The guest arena ([`crate::arena`]) had no room for these points'
    /// return shadows; `used` of `size` bytes were handed out.
    ArenaFull {
        points: Vec<&'static str>,
        used: u32,
        size: u32,
    },
}

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Conflict::TwoImplementations { point, addr, a, b } => {
                write!(f, "{point} ({addr:#010x}): implemented by both {a} and {b}")
            }
            Conflict::Unordered {
                point,
                addr,
                kind,
                a,
                b,
            } => write!(
                f,
                "{point} ({addr:#010x}): {a} and {b} both hook it {} with no order between them",
                kind.as_str()
            ),
            Conflict::Cycle {
                point,
                addr,
                features,
            } => write!(
                f,
                "{point} ({addr:#010x}): after_feature cycle among {}",
                features.join(", ")
            ),
            Conflict::BeforeOnOpaque { point, feature } => write!(
                f,
                "{point}: {feature} puts a `before` on a point whose signature is not read"
            ),
            Conflict::TwoNames { addr, a, b } => {
                write!(f, "{addr:#010x} is named both {a} and {b}")
            }
            Conflict::DuplicateFeature(id) => write!(f, "two features have the id {id}"),
            Conflict::ArenaFull { points, used, size } => write!(
                f,
                "guest arena full ({used:#x} of {size:#x} bytes used): no return shadow for {} hooked points: {}",
                points.len(),
                points.join(", ")
            ),
        }
    }
}

/// Everything at one address, in run order.
#[derive(Clone)]
pub struct Chain {
    pub point: &'static Point,
    pub addr: u32,
    /// Where the body is called from when something runs after it.
    pub shadow: Option<u32>,
    pub observe_before: Vec<Hook>,
    pub before: Vec<Hook>,
    pub implement: Option<Hook>,
    /// Outermost first; they run in reverse.
    pub after: Vec<Hook>,
    pub observe_after: Vec<Hook>,
}

/// [`Chain::override_name`] of a chain at `point` holding hooks of
/// `features` (in any order, repeats allowed).
pub fn override_name<'a>(point: &Point, features: impl IntoIterator<Item = &'a str>) -> String {
    let features: std::collections::BTreeSet<_> = features.into_iter().collect();
    format!("plan:{}[{}]", point.name, features.into_iter().collect::<Vec<_>>().join(","))
}

impl Chain {
    /// The name the installed chain's override has in the dispatch:
    /// `plan:<point>[<features, sorted>]`. A second executor's allow list
    /// names chains by it, so a feature that joins a chain changes the name
    /// and the chain is refused until the list names it too.
    pub fn override_name(&self) -> String {
        override_name(self.point, self.hooks().map(|h| h.feature))
    }
    pub fn hooks(&self) -> impl Iterator<Item = &Hook> {
        self.observe_before
            .iter()
            .chain(&self.before)
            .chain(&self.implement)
            .chain(&self.after)
            .chain(&self.observe_after)
    }
    pub fn needs_shadow(&self) -> bool {
        !self.after.is_empty() || !self.observe_after.is_empty()
    }
    /// Whether the placed chain may run on the pipelined render thread,
    /// or the hooks that keep it off and why. A chain with something after
    /// the body calls the body through its shadow with a Rust continuation,
    /// which a fallback cannot resume, so every hook in it is refused;
    /// otherwise the hooks not marked [`context_only`](crate::HookRef::context_only)
    /// are.
    pub fn render_thread(&self) -> Result<(), Vec<(&Hook, &'static str)>> {
        let refused: Vec<_> = if self.needs_shadow() {
            self.hooks()
                .map(|h| {
                    (
                        h,
                        "runs after the body: a Rust continuation a fallback cannot resume",
                    )
                })
                .collect()
        } else {
            self.hooks()
                .filter(|h| !h.context_only)
                .map(|h| (h, "not marked context-only"))
                .collect()
        };
        if refused.is_empty() {
            Ok(())
        } else {
            Err(refused)
        }
    }
}

/// The result of [`crate::Registry::build`]: what to install.
#[derive(Clone)]
pub struct Plan {
    pub features: Vec<FeatureState>,
    pub chains: BTreeMap<u32, Chain>,
    pub allocs: Vec<Alloc>,
    /// Functions of ours at arena addresses ([`crate::Builder::entry`]).
    pub entries: Vec<crate::Entry>,
    /// Hooks dropped and why.
    pub notes: Vec<String>,
    /// Hooks on hot points: they leave the direct-call fast path.
    pub warnings: Vec<String>,
    /// Where our strings are served from, one line per source.
    pub locale: Vec<String>,
    /// Each built feature's snapshot policy, in build order.
    pub snapshot: Vec<crate::FeatureSnapshot>,
    /// Guest functions the on features' Rust calls, by this image's
    /// address ([`crate::Builder::calls_guest`]): lift roots.
    pub calls_guest: BTreeMap<u32, &'static Point>,
    /// The same callees with the feature that declared each, as (feature,
    /// address): `h2 graph` links a feature's Rust ports to them (`declared`
    /// edges).
    pub calls_by_feature: Vec<(&'static str, u32)>,
    /// The rows the tick driver runs ([`crate::tick`]), in run order.
    pub tick_rows: Vec<crate::tick::Row>,
    pub render_rows: Vec<crate::render_rows::Row>,
    /// Guest functions on features' Rust replaces with no hook at the entry
    /// ([`crate::Builder::replaces_guest_at`]), by this image's address,
    /// with the feature.
    pub replaced_at: BTreeMap<u32, (&'static Point, &'static str)>,
}

/// The `locale` facade's declarations (see [`crate::locale`]).
pub(crate) struct LocaleInput {
    pub sources: Vec<crate::locale::Source>,
    pub shared: crate::locale::Sources,
    pub server: Option<&'static str>,
}

/// Fills the shared sources and, when no native implementation serves
/// them, adds the bridge's `before` on `LOCALE_FIND`.
fn place_locale(
    locale: LocaleInput,
    off: &BTreeMap<&'static str, String>,
    placed: &mut Vec<(u32, Hook)>,
    notes: &mut Vec<String>,
    addrs: &dyn ImageAddrs,
) -> Vec<String> {
    use guest_layout::points::LOCALE_FIND;
    let sources: Vec<_> = locale
        .sources
        .into_iter()
        .filter(|s| !off.contains_key(s.feature))
        .collect();
    locale.shared.fill(
        sources
            .iter()
            .map(|s| std::sync::Arc::clone(&s.f))
            .collect(),
    );
    if sources.is_empty() {
        return Vec::new();
    }
    let native = locale.server.filter(|f| {
        placed.iter().any(|(_, h)| {
            h.feature == *f && h.kind() == Kind::Implement && h.point.name == LOCALE_FIND.name
        })
    });
    let by = match native {
        Some(f) => format!("served by {f}"),
        None => match addrs.resolve(&LOCALE_FIND) {
            Some(addr) => {
                let shared = locale.shared.clone();
                placed.push((
                    addr,
                    Hook {
                        feature: "locale",
                        point: &LOCALE_FIND,
                        run: crate::Run::Before(std::sync::Arc::new(move |c: &mut crate::Call| {
                            match shared.find(c.cpu.edi) {
                                Some(a) => {
                                    c.cpu.eax = a;
                                    Ok(crate::Flow::Return(c.ret(0)?))
                                }
                                None => Ok(crate::Flow::Continue),
                            }
                        })),
                        order: crate::Order::Default,
                        after_features: Vec::new(),
                        optional: false,
                        label: "sources",
                        // Reads edi, the sources' boot-fixed answers, and
                        // the stack it returns through.
                        context_only: true,
                        resume_sites: &[],
                        generated_sites: &[],
                        replaces_guest: false,
                        when_shared: None,
                        source: std::panic::Location::caller(),
                    },
                ));
                "served by the locale bridge".to_owned()
            }
            None => {
                notes.push(
                    "locale: LOCALE_FIND is not in this image; our strings are not served".into(),
                );
                "not served".to_owned()
            }
        },
    };
    sources
        .iter()
        .map(|s| format!("locale source {}:{} ({by})", s.feature, s.label))
        .collect()
}

pub(crate) fn build(
    mut features: Vec<FeatureState>,
    hooks: Vec<Hook>,
    calls: Vec<crate::GuestCallDecl>,
    mut allocs: Vec<Alloc>,
    mut entries: Vec<crate::Entry>,
    mut arena: Arena,
    locale: LocaleInput,
    addrs: &dyn ImageAddrs,
) -> Result<Plan, Vec<Conflict>> {
    let mut conflicts = Vec::new();
    let mut seen = BTreeSet::new();
    for f in &features {
        if !seen.insert(f.id) {
            conflicts.push(Conflict::DuplicateFeature(f.id));
        }
    }

    // Missing points: drop optional hooks, turn other features off.
    let mut notes = Vec::new();
    let mut off: BTreeMap<&'static str, String> = BTreeMap::new();
    let mut placed = Vec::new();
    for h in hooks {
        match addrs.resolve(h.point) {
            Some(addr) => placed.push((addr, h)),
            None if h.optional || h.point.class == Class::Optional => notes.push(format!(
                "{}: {} {} dropped: {} is not in this image",
                h.feature,
                h.kind().as_str(),
                h.label,
                h.point.name
            )),
            None => {
                off.entry(h.feature)
                    .or_insert_with(|| format!("{} is not in this image", h.point.name));
            }
        }
    }
    let mut called = Vec::new();
    for c in calls {
        match addrs.resolve(c.point) {
            Some(addr) => called.push((addr, c)),
            None => {
                off.entry(c.feature)
                    .or_insert_with(|| format!("{} (called) is not in this image", c.point.name));
            }
        }
    }
    let called: Vec<_> = called.into_iter().filter(|(_, c)| !off.contains_key(c.feature)).collect();
    let calls_guest = called.iter().filter(|(_, c)| !c.replaced).map(|(addr, c)| (*addr, c.point)).collect();
    let calls_by_feature = called.iter().filter(|(_, c)| !c.replaced).map(|(addr, c)| (c.feature, *addr)).collect();
    let replaced_at = called.iter().filter(|(_, c)| c.replaced).map(|(addr, c)| (*addr, (c.point, c.feature))).collect();
    for f in &mut features {
        if let Some(reason) = off.get(f.id) {
            notes.push(format!("{}: off: {reason}", f.id));
            f.off = Some(reason.clone());
        }
    }
    placed.retain(|(_, h)| !off.contains_key(h.feature));
    allocs.retain(|a| !off.contains_key(a.feature));
    entries.retain(|e| !off.contains_key(e.feature));
    let locale_lines = place_locale(locale, &off, &mut placed, &mut notes, addrs);

    // Tick rows are not chain hooks: the driver runs them at their places.
    let (rows, placed): (Vec<_>, Vec<_>) =
        placed.into_iter().partition(|(_, h)| matches!(h.run, crate::Run::Tick(..)));
    let tick_rows = order_rows(rows, &mut conflicts);
    let mut groups = BTreeMap::new();
    let mut chain_hooks = Vec::new();
    for (addr, h) in placed {
        if let crate::Run::Render(at, kind, _) = &h.run {
            groups.entry((*at, *kind, addr)).or_insert_with(Vec::new).push(h);
        } else {
            chain_hooks.push((addr, h));
        }
    }
    let mut render_rows = Vec::new();
    for ((at, kind, addr), list) in groups {
        match order(list[0].point, addr, kind, list) {
            Ok(sorted) => {
                for h in sorted {
                    if let crate::Run::Render(_, _, run) = h.run {
                        render_rows.push(crate::render_rows::Row { feature: h.feature, at, label: h.label, source: h.source, run });
                    }
                }
            }
            Err(mut c) => conflicts.append(&mut c),
        }
    }
    let placed = chain_hooks;

    // Group by address; one name per address.
    let mut by_addr: BTreeMap<u32, Vec<Hook>> = BTreeMap::new();
    for (addr, h) in placed {
        by_addr.entry(addr).or_default().push(h);
    }
    let presentation = features.iter().filter(|f| f.presentation_only)
        .map(|f| f.id).collect::<BTreeSet<_>>();
    let mut chains = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut no_shadow = Vec::new();
    for (addr, hooks) in by_addr {
        let point = hooks[0].point;
        if let Some(other) = hooks.iter().find(|h| h.point.name != point.name) {
            conflicts.push(Conflict::TwoNames {
                addr,
                a: point.name,
                b: other.point.name,
            });
            continue;
        }
        let mut chain = Chain {
            point,
            addr,
            shadow: None,
            observe_before: Vec::new(),
            before: Vec::new(),
            implement: None,
            after: Vec::new(),
            observe_after: Vec::new(),
        };
        let mut kinds: BTreeMap<Kind, Vec<Hook>> = BTreeMap::new();
        for h in hooks {
            if h.kind() == Kind::Before && point.sig.is_opaque() {
                conflicts.push(Conflict::BeforeOnOpaque {
                    point: point.name,
                    feature: h.feature,
                });
            }
            kinds.entry(h.kind()).or_default().push(h);
        }
        for (kind, list) in kinds {
            if kind == Kind::Implement {
                if list.len() > 1 {
                    conflicts.push(Conflict::TwoImplementations {
                        point: point.name,
                        addr,
                        a: list[0].feature,
                        b: list[1].feature,
                    });
                }
                chain.implement = list.into_iter().next();
                continue;
            }
            let sorted = match order(point, addr, kind, list) {
                Ok(s) => s,
                Err(mut c) => {
                    conflicts.append(&mut c);
                    continue;
                }
            };
            match kind {
                Kind::ObserveBefore => chain.observe_before = sorted,
                Kind::Before => chain.before = sorted,
                Kind::After => chain.after = sorted,
                Kind::ObserveAfter => chain.observe_after = sorted,
                Kind::Implement => unreachable!(),
            }
        }
        if point.hot {
            warnings.push(format!(
                "{} ({addr:#010x}) is hot: hooking it leaves the direct-call fast path",
                point.name
            ));
        }
        if chain.needs_shadow() {
            let presentation_only = chain.after.iter().chain(&chain.observe_after)
                .all(|h| presentation.contains(h.feature));
            match arena.alloc_shadow(presentation_only) {
                Some(s) => {
                    chain.shadow = Some(s);
                    allocs.push(Alloc {
                        feature: "(plan)",
                        addr: s,
                        len: arena::SHADOW_STRIDE,
                        perms: runtime::guest::Permissions::RX,
                        presentation_only,
                    });
                }
                None => no_shadow.push(point.name),
            }
        }
        chains.insert(addr, chain);
    }
    if !no_shadow.is_empty() {
        conflicts.push(Conflict::ArenaFull {
            points: no_shadow,
            used: arena.used(),
            size: arena::ARENA_SIZE,
        });
    }
    if conflicts.is_empty() {
        // Mapping order also determines physical placement in guest RAM.
        allocs.sort_by_key(|a| a.presentation_only);
        Ok(Plan {
            features,
            chains,
            allocs,
            entries,
            notes,
            warnings,
            locale: locale_lines,
            snapshot: Vec::new(),
            calls_guest,
            calls_by_feature,
            tick_rows,
            render_rows,
            replaced_at,
        })
    } else {
        Err(conflicts)
    }
}

/// The rows in run order: by place, then kind, each group sorted as hooks
/// at one point are ([`order`]).
fn order_rows(rows: Vec<(u32, Hook)>, conflicts: &mut Vec<Conflict>) -> Vec<crate::tick::Row> {
    let mut groups: BTreeMap<((u8, &'static str), Kind), (u32, &'static Point, Vec<Hook>)> = BTreeMap::new();
    for (addr, h) in rows {
        let crate::Run::Tick(at, _) = &h.run else { continue };
        let key = (crate::tick::place_order(at), h.kind());
        groups.entry(key).or_insert_with(|| (addr, h.point, Vec::new())).2.push(h);
    }
    let mut out = Vec::new();
    for (((_, _), kind), (addr, point, list)) in groups {
        match order(point, addr, kind, list) {
            Ok(sorted) => out.extend(sorted.iter().filter_map(crate::tick::Row::of)),
            Err(mut c) => conflicts.append(&mut c),
        }
    }
    out
}

/// Sorts one kind's hooks at one point; refuses unordered mutating pairs
/// and cycles.
fn order(
    point: &'static Point,
    addr: u32,
    kind: Kind,
    mut list: Vec<Hook>,
) -> Result<Vec<Hook>, Vec<Conflict>> {
    list.sort_by(|a, b| (a.order, a.feature).cmp(&(b.order, b.feature)));
    let present: BTreeSet<&str> = list.iter().map(|h| h.feature).collect();
    // `edges[i]` holds the hooks that must sit outside hook i.
    let outside = |h: &Hook| -> Vec<&'static str> {
        h.after_features
            .iter()
            .copied()
            .filter(|f| present.contains(f) && *f != h.feature)
            .collect()
    };
    let mut conflicts = Vec::new();
    if kind.mutates() {
        for i in 0..list.len() {
            for j in i + 1..list.len() {
                let (a, b) = (&list[i], &list[j]);
                if a.feature == b.feature || a.order != b.order {
                    continue;
                }
                let related =
                    a.after_features.contains(&b.feature) || b.after_features.contains(&a.feature);
                if !related {
                    conflicts.push(Conflict::Unordered {
                        point: point.name,
                        addr,
                        kind,
                        a: a.feature,
                        b: b.feature,
                    });
                }
            }
        }
    }
    // Kahn's algorithm, taking the first ready hook in (order, id) order.
    let mut out = Vec::with_capacity(list.len());
    let mut left = list;
    while !left.is_empty() {
        let ready = left.iter().position(|h| {
            outside(h).iter().all(|f| {
                // Every hook of `f` (within this order class or not) placed.
                !left.iter().any(|o| o.feature == *f)
            })
        });
        match ready {
            Some(i) => out.push(left.remove(i)),
            None => {
                conflicts.push(Conflict::Cycle {
                    point: point.name,
                    addr,
                    features: left.iter().map(|h| h.feature).collect(),
                });
                break;
            }
        }
    }
    if conflicts.is_empty() {
        Ok(out)
    } else {
        Err(conflicts)
    }
}

impl Plan {
    /// One line per feature, then one per address with its chain in run
    /// order (`h2 features plan`; boot logs it).
    pub fn text(&self) -> String {
        let mut s = String::new();
        for f in &self.features {
            match &f.off {
                None => s.push_str(&format!("feature {}: on\n", f.id)),
                Some(r) => s.push_str(&format!("feature {}: off ({r})\n", f.id)),
            }
        }
        for c in self.chains.values() {
            let mut links = Vec::new();
            let names = |hs: &[Hook]| -> String {
                hs.iter()
                    .map(|h| format!("{}:{}", h.feature, h.label))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            if !c.observe_before.is_empty() {
                links.push(format!("observe_before [{}]", names(&c.observe_before)));
            }
            if !c.before.is_empty() {
                links.push(format!("before [{}]", names(&c.before)));
            }
            links.push(match &c.implement {
                Some(h) => format!("implement {}:{}", h.feature, h.label),
                None => "original".into(),
            });
            if !c.after.is_empty() {
                let mut rev = c.after.clone();
                rev.reverse();
                links.push(format!("after [{}]", names(&rev)));
            }
            if !c.observe_after.is_empty() {
                links.push(format!("observe_after [{}]", names(&c.observe_after)));
            }
            s.push_str(&format!(
                "{:#010x} {}: {}\n",
                c.addr,
                c.point.name,
                links.join(" -> ")
            ));
        }
        s.push_str(&self.tick_text());
        for row in &self.render_rows {
            s.push_str(&format!("render {:?}: {}:{}\n", row.at, row.feature, row.label));
        }
        for e in &self.entries {
            s.push_str(&format!(
                "{:#010x} entry {}:{}\n",
                e.addr, e.feature, e.label
            ));
        }
        for l in &self.locale {
            s.push_str(&format!("{l}\n"));
        }
        for n in &self.notes {
            s.push_str(&format!("note: {n}\n"));
        }
        for w in &self.warnings {
            s.push_str(&format!("warning: {w}\n"));
        }
        s
    }

    /// The tick rows, one line per place: `tick start: observe_before [f:l]
    /// -> before [f:l]`, `tick after <row>: ...`, `tick end: after [...]
    /// -> observe_after [...]` (`after` rows listed in run order).
    pub fn tick_text(&self) -> String {
        use crate::tick::{At, RowRun};
        let mut places: Vec<At> = Vec::new();
        for r in &self.tick_rows {
            if !places.contains(&r.at) {
                places.push(r.at);
            }
        }
        places.sort_by_key(crate::tick::place_order);
        let mut s = String::new();
        for at in places {
            let mut links = Vec::new();
            for (name, pick) in [
                ("observe_before", 0u8),
                ("before", 1),
                ("after", 2),
                ("observe_after", 3),
            ] {
                let mut names: Vec<String> = self
                    .tick_rows
                    .iter()
                    .filter(|r| r.at == at)
                    .filter(|r| {
                        matches!(
                            (&r.run, pick),
                            (RowRun::ObserveBefore(_), 0)
                                | (RowRun::Before(_), 1)
                                | (RowRun::After(_), 2)
                                | (RowRun::ObserveAfter(_), 3)
                        )
                    })
                    .map(|r| format!("{}:{}", r.feature, r.label))
                    .collect();
                if pick == 2 {
                    names.reverse();
                }
                if !names.is_empty() {
                    links.push(format!("{name} [{}]", names.join(", ")));
                }
            }
            let place = match at {
                At::Start => "start".to_owned(),
                At::After(n) => format!("after {n}"),
                At::End => "end".to_owned(),
            };
            s.push_str(&format!("tick {place}: {}\n", links.join(" -> ")));
        }
        s
    }

    /// What boot prints after installation. The summary counts installed
    /// points and entries; the full listing describes the plan as built.
    pub fn startup_text(&self, installed: &crate::Installed, verbose: bool) -> String {
        let mut text = if verbose {
            self.text()
        } else {
            let off: Vec<_> = self
                .features
                .iter()
                .filter(|f| f.off.is_some() || installed.off_reason(f.id).is_some())
                .map(|f| f.id)
                .collect();
            let off_names = if off.is_empty() {
                String::new()
            } else {
                format!(" ({})", off.join(", "))
            };
            let points = self
                .chains
                .keys()
                .filter(|addr| installed.placed.contains(addr))
                .count();
            let entries = self
                .entries
                .iter()
                .filter(|e| installed.placed.contains(&e.addr))
                .count();
            let mut text = format!(
                "{} features on, {} off{off_names}, {points} hooked points, {entries} entries; H2_FEATURE_PLAN=1 lists them\n",
                self.features.len() - off.len(),
                off.len(),
            );
            for n in &self.notes {
                text.push_str(&format!("note: {n}\n"));
            }
            text
        };
        // Without `H2_FEATURE_PLAN=1` a pruned original is a count, not a
        // line per hook; the off features are named in the summary.
        let pruned = |n: &str| n.ends_with("has no generated original");
        let mut dropped = 0;
        for n in &installed.notes {
            if !verbose && pruned(n) {
                if n.contains(" dropped: ") {
                    dropped += 1;
                }
                continue;
            }
            text.push_str(n);
            text.push('\n');
        }
        if dropped > 0 {
            text.push_str(&format!(
                "{dropped} hooks dropped (no generated original); H2_FEATURE_PLAN=1 lists them\n"
            ));
        }
        text
    }

    /// The guest pages to map for the allocations `keep` accepts, each
    /// page once, in allocation order (which sets their physical placement
    /// in guest RAM).
    pub fn mappings(&self, keep: impl Fn(&Alloc) -> bool) -> Vec<GuestMapping> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for a in self.allocs.iter().filter(|a| keep(a)) {
            let (addr, len) = arena::mapping(a.addr, a.len);
            if seen.insert(addr) {
                out.push(GuestMapping {
                    addr,
                    len,
                    perms: a.perms,
                    presentation_only: a.presentation_only,
                });
            } else {
                debug_assert!(
                    out.iter().any(|m| m.addr == addr && m.len == len && m.perms == a.perms),
                    "{}'s allocation at {:#010x} shares a page with another protection",
                    a.feature,
                    a.addr
                );
            }
        }
        out
    }

    /// The plan's allocations as a recorded layout ([`arena::Pin`]s): what a
    /// snapshot stores so a later build can pin to it
    /// ([`crate::Registry::pin_layout`]).
    pub fn alloc_table(&self) -> Vec<arena::Pin> {
        arena::pins_of(&self.allocs)
    }

    /// Bytes of guest pages the plan maps (`len` of every [`Self::mappings`]).
    pub fn arena_used(&self) -> u32 {
        self.mappings(|_| true).iter().map(|m| m.len).sum()
    }

    /// The function entries whose guest bodies no chain can reach, so the
    /// lift may leave them out (docs/recompiler/emit/lift-pruning.md, "The replaced
    /// list"): the chain's implementation is marked
    /// [`replaces_guest`](crate::HookRef::replaces_guest), the address is
    /// one of `entries` (the analyser's function entries), and no hook in
    /// the chain resumes into generated code. Anything else at the point
    /// (`before`, `after`, observers) wraps the implementation, not the
    /// guest body. Off features have no chains, so a switch that turns the
    /// replacing feature off removes its entry.
    pub fn replaced(&self, entries: &BTreeSet<u32>) -> BTreeMap<u32, &'static Point> {
        self.chains
            .values()
            .filter(|c| entries.contains(&c.addr))
            .filter(|c| c.implement.as_ref().is_some_and(|h| h.replaces_guest))
            .filter(|c| {
                c.hooks()
                    .all(|h| h.resume_sites.is_empty() && h.generated_sites.is_empty())
            })
            .map(|c| (c.addr, c.point))
            .chain(
                self.replaced_at
                    .iter()
                    .filter(|(addr, _)| entries.contains(addr))
                    .map(|(&addr, &(point, _))| (addr, point)),
            )
            .collect()
    }

    /// Whether `feature` is in the plan and on.
    pub fn is_on(&self, feature: &str) -> bool {
        self.features
            .iter()
            .any(|f| f.id == feature && f.off.is_none())
    }
}

/// [`Plan::replaced`] in every one of `plans` (one per boot profile): an
/// entry replaced in one profile and kept in another stays lifted, since
/// one image serves them all. No plans, nothing replaced.
pub fn replaced_in_every<'a>(
    plans: impl IntoIterator<Item = &'a Plan>,
    entries: &BTreeSet<u32>,
) -> BTreeMap<u32, &'static Point> {
    let mut out: Option<BTreeMap<u32, &'static Point>> = None;
    for plan in plans {
        let here = plan.replaced(entries);
        out = Some(match out {
            None => here,
            Some(mut acc) => {
                acc.retain(|addr, p| here.get(addr).is_some_and(|q| q.name == p.name));
                acc
            }
        });
    }
    out.unwrap_or_default()
}
