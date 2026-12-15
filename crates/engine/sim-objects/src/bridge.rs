//! The one router every step seam crosses (docs/dev/game-capabilities.md,
//! "Migration", slice 5): hit aftermath, gravity, floating, grenades, the
//! grenade launch, equipment, weapons, projectiles, turret detach and
//! machines. A seam's registry ([`Registry`]) holds what each game
//! registered under its model word for the seam's capability
//! ([`game_registry::Capability`]), Halo 2's included ([`crate::native`]):
//!
//! | Entry | The game… | Its objects run |
//! |---|---|---|
//! | [`Entry::Step`] | has the capability, by a step of its own | that step |
//! | [`Entry::Native`] | has it, by the engine's own update | the engine's update in place, no step call (Halo 2's) |
//! | [`Entry::Host`] | has it, by Halo 2's rules on its converted fields | the native entry's |
//! | [`Entry::Off`] | lacks it, and its objects never do it | nothing |
//!
//! The router ([`Registry::route`]) takes two model words: the one whose
//! rules are wanted (the match's movement model for a seam the match gates,
//! [`gated`]; the object's own word for the others) and the one the
//! object's data is in ([`model_of`]). Each resolves through its entry (a
//! host to the native entry's word). They meet or the object is a named gap
//! ([`Missing`], [`note_gap`]), and the caller runs the engine's own code:
//!
//! | Wanted resolves to | Data resolves to | Route |
//! |---|---|---|
//! | another word | a game's own step | a gap: the match does not enable it ([`Why::Refused`]) |
//! | `w` | `w` | `w`'s step ([`Route::Step`]) or native update ([`Route::Native`]) |
//! | anything | off | nothing ([`Route::Off`]): the object's game never does it |
//! | `w` | another word | a gap: the object lacks `w`'s data |
//! | off | a word | a gap: the object's data is not run |
//! | a word with no entry, or a host with no native entry | anything | a gap: no step for the word |
//!
//! The router has no game arm: Halo 2's objects reach Halo 2's update
//! through its native entries, and a process that registers nothing routes
//! every object to a gap.
//!
//! The data's word is the definition's home: the game of its format
//! (`sim_tags::formats`, [`MovementModel::of_format`]). The image does not
//! yet record a bridge per datum and capability; [`model_of`] is where the
//! recorded word is read once it does.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Arc, Mutex};

pub use game_registry::Capability;
use sim_tags::formats::TagFormat;

use crate::movement::MovementModel;

/// The capabilities whose steps cross this router, in catalogue order.
pub const SEAMS: [Capability; 10] = [
    Capability::UnitHitAftermath,
    Capability::Gravity,
    Capability::Floating,
    Capability::Grenades,
    Capability::GrenadeLaunch,
    Capability::Equipment,
    Capability::WeaponFire,
    Capability::Projectiles,
    Capability::VehicleDetach,
    Capability::Machines,
];

/// Whether the match's movement model picks the rules an object of the
/// seam runs (decision 1 of docs/games/h3/weapon-sim.md: the data and the
/// match must both be the game's). A seam that is not gated runs each
/// object by its own data's word.
pub const fn gated(capability: Capability) -> bool {
    !matches!(capability, Capability::Floating | Capability::VehicleDetach | Capability::Machines)
}

/// The model word a definition's data is in for `capability`: the
/// definition's home, the game of its format in the loaded map's format
/// table. The datum is the full salted datum.
pub fn model_of(capability: Capability, datum: u32) -> MovementModel {
    let _ = capability;
    MovementModel::of_format(sim_tags::formats::of(datum))
}

/// What one game registered for a seam.
pub enum Entry<T: ?Sized> {
    /// A step of its own.
    Step(Arc<T>),
    /// The engine's own update, which the caller runs in place.
    Native,
    /// Halo 2's rules on its converted fields: the native entry's.
    Host,
    /// Its objects never do it.
    Off,
}

impl<T: ?Sized> Clone for Entry<T> {
    fn clone(&self) -> Self {
        match self {
            Entry::Step(s) => Entry::Step(s.clone()),
            Entry::Native => Entry::Native,
            Entry::Host => Entry::Host,
            Entry::Off => Entry::Off,
        }
    }
}

impl<T: ?Sized> Entry<T> {
    /// The entry's kind, without its step.
    pub fn kind(&self) -> Kind {
        match self {
            Entry::Step(_) => Kind::Step,
            Entry::Native => Kind::Native,
            Entry::Host => Kind::Host,
            Entry::Off => Kind::Off,
        }
    }
}

/// An entry's kind ([`Entry::kind`]), as the route table reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Step,
    Native,
    Host,
    Off,
}

impl Kind {
    pub const fn word(self) -> &'static str {
        match self {
            Kind::Step => "step",
            Kind::Native => "native",
            Kind::Host => "host",
            Kind::Off => "off",
        }
    }
}

/// What an object runs for a seam.
pub enum Route<'a, T: ?Sized> {
    /// The word's native entry: the engine's own update, in place.
    Native(MovementModel),
    /// The word's registered step.
    Step(MovementModel, &'a T),
    /// The wanted game and the object's both answer off: nothing runs.
    Off,
    /// No bridge: a named gap ([`note_gap`]), and the engine's own code runs.
    Gap(Missing),
}

impl<T: ?Sized> fmt::Debug for Route<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Route::Native(m) => write!(f, "Native({m})"),
            Route::Step(m, _) => write!(f, "Step({m})"),
            Route::Off => f.write_str("Off"),
            Route::Gap(m) => write!(f, "Gap({m:?})"),
        }
    }
}

/// Why an object has no bridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// The word registered nothing for the seam.
    NoEntry(MovementModel),
    /// The word hosts the seam and no native entry is registered.
    NoNative(MovementModel),
    /// The wanted word's rules and the object's data do not meet.
    Apart,
    /// The object's data is a game's with a step of its own, and the
    /// wanted word is another: the match does not enable that game's step.
    Refused,
}

/// An object with no bridge for a seam.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Missing {
    /// The word whose rules were wanted.
    pub want: MovementModel,
    /// The word the object's data is in.
    pub data: MovementModel,
    pub why: Why,
}

/// The registered entries of one seam, one per model word.
pub struct Registry<T: ?Sized>(Vec<(MovementModel, Entry<T>)>);

impl<T: ?Sized> Default for Registry<T> {
    fn default() -> Self {
        Registry(Vec::new())
    }
}

impl<T: ?Sized> Clone for Registry<T> {
    fn clone(&self) -> Self {
        Registry(self.0.clone())
    }
}

impl<T: ?Sized> Registry<T> {
    /// Sets `model`'s entry, replacing an earlier one.
    pub fn insert(&mut self, model: MovementModel, entry: Entry<T>) {
        self.0.retain(|(m, _)| *m != model);
        self.0.push((model, entry));
    }

    /// `model`'s entry, if it registered one.
    pub fn entry(&self, model: MovementModel) -> Option<&Entry<T>> {
        self.0.iter().find(|(m, _)| *m == model).map(|(_, e)| e)
    }

    /// `model`'s own step, if it registered one.
    pub fn step(&self, model: MovementModel) -> Option<&T> {
        match self.entry(model)? {
            Entry::Step(s) => Some(&**s),
            _ => None,
        }
    }

    /// `model`'s own step, shared.
    pub fn step_arc(&self, model: MovementModel) -> Option<Arc<T>> {
        match self.entry(model)? {
            Entry::Step(s) => Some(s.clone()),
            _ => None,
        }
    }

    /// Whether nothing is registered.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether any word registered a step of its own: a host asks before it
    /// reads what a step would need.
    pub fn has_steps(&self) -> bool {
        self.0.iter().any(|(_, e)| matches!(e, Entry::Step(_)))
    }

    /// Every word's own step, in registration order.
    pub fn steps(&self) -> impl Iterator<Item = (MovementModel, &T)> {
        self.0.iter().filter_map(|(m, e)| match e {
            Entry::Step(s) => Some((*m, &**s)),
            _ => None,
        })
    }

    /// The word `model`'s rules come from: itself, the native entry's for a
    /// host, `None` for off.
    fn resolve(&self, model: MovementModel) -> Result<Option<MovementModel>, Why> {
        match self.entry(model) {
            None => Err(Why::NoEntry(model)),
            Some(Entry::Off) => Ok(None),
            Some(Entry::Step(_) | Entry::Native) => Ok(Some(model)),
            Some(Entry::Host) => match self.0.iter().find(|(_, e)| matches!(e, Entry::Native)) {
                Some((native, _)) => Ok(Some(*native)),
                None => Err(Why::NoNative(model)),
            },
        }
    }

    /// The route of an object whose data is in `data` when `want`'s rules
    /// are wanted (the module's table).
    pub fn route(&self, want: MovementModel, data: MovementModel) -> Route<'_, T> {
        let gap = |why| Route::Gap(Missing { want, data, why });
        // The object carries a game's own step and another word's rules are
        // wanted: the match refuses it, whatever the wanted word registered.
        if want != data && matches!(self.entry(data), Some(Entry::Step(_))) {
            return gap(Why::Refused);
        }
        let w = match self.resolve(want) {
            Ok(w) => w,
            Err(why) => return gap(why),
        };
        let d = match self.resolve(data) {
            Ok(d) => d,
            Err(why) => return gap(why),
        };
        match (w, d) {
            // The object's game never does it: nothing, whatever is wanted.
            (_, None) => Route::Off,
            (Some(w), Some(d)) if w == d => match self.entry(w) {
                Some(Entry::Step(s)) => Route::Step(w, &**s),
                _ => Route::Native(w),
            },
            _ => gap(Why::Apart),
        }
    }
}

/// A value the composition root publishes at startup and every tick reads:
/// a read takes no lock and no count. Each change publishes a new value
/// behind an atomic pointer; the old one is leaked, so a reader's
/// reference stays valid (changes are a few dozen at startup, and a test's
/// registrations).
pub struct Published<V> {
    current: AtomicPtr<Arc<V>>,
    write: Mutex<()>,
}

impl<V: Clone + Send + Sync + 'static> Published<V> {
    pub const fn new() -> Self {
        Published { current: AtomicPtr::new(std::ptr::null_mut()), write: Mutex::new(()) }
    }

    /// The value as published so far; `init` publishes the first one.
    pub fn load_or(&self, init: impl FnOnce() -> V) -> &'static Arc<V> {
        let p = self.current.load(Ordering::Acquire);
        if !p.is_null() {
            // SAFETY: `current` only ever holds null or a pointer from
            // `Box::into_raw` in `update_or`, which is never freed.
            return unsafe { &*p };
        }
        self.update_or(init, |_| {});
        // SAFETY: as above; `update_or` published a non-null pointer.
        unsafe { &*self.current.load(Ordering::Acquire) }
    }

    /// Changes the value, starting from `init` when nothing is published:
    /// readers see the new one on their next read.
    pub fn update_or(&self, init: impl FnOnce() -> V, f: impl FnOnce(&mut V)) {
        let _held = self.write.lock().unwrap_or_else(|e| e.into_inner());
        let p = self.current.load(Ordering::Acquire);
        // SAFETY: as in `load_or`; writers are serialised by `write`.
        let mut v = if p.is_null() { init() } else { V::clone(unsafe { &*p }) };
        f(&mut v);
        self.current.store(Box::into_raw(Box::new(Arc::new(v))), Ordering::Release);
    }
}

impl<V: Default + Clone + Send + Sync + 'static> Published<V> {
    /// The value as published so far, the default before the first change.
    pub fn load(&self) -> &'static Arc<V> {
        self.load_or(V::default)
    }

    /// Changes the value, starting from the default.
    pub fn update(&self, f: impl FnOnce(&mut V)) {
        self.update_or(V::default, f);
    }
}

impl<V: Clone + Send + Sync + 'static> Default for Published<V> {
    fn default() -> Self {
        Self::new()
    }
}

/// A process-wide registry: the composition root fills it at startup
/// ([`Global::insert`]); the hosts' default. Reads take no lock
/// ([`Published`]).
pub struct Global<T: ?Sized>(Published<Registry<T>>);

impl<T: ?Sized + Send + Sync + 'static> Global<T> {
    pub const fn new() -> Self {
        Global(Published::new())
    }

    /// The registry as filled so far, without a lock or a count.
    pub fn load(&self) -> &'static Arc<Registry<T>> {
        self.0.load_or(Registry::default)
    }

    /// The registry as filled so far, shared.
    pub fn get(&self) -> Arc<Registry<T>> {
        self.load().clone()
    }

    /// Sets `model`'s entry.
    pub fn insert(&self, model: MovementModel, entry: Entry<T>) {
        self.update(|r| r.insert(model, entry));
    }

    /// Changes the registry: a new one is published, readers see it on
    /// their next read.
    pub fn update(&self, f: impl FnOnce(&mut Registry<T>)) {
        self.0.update_or(Registry::default, f);
    }
}

impl<T: ?Sized + Send + Sync + 'static> Default for Global<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// One gap: an object with no bridge for a seam.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Gap {
    pub capability: Capability,
    pub missing: Missing,
    /// The definition's salted datum (0 when the caller has none).
    pub definition: u32,
}

impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Missing { want, data, why } = self.missing;
        let (cap, def) = (self.capability.word(), self.definition);
        match why {
            Why::NoEntry(m) => write!(f, "{cap} {want}: {m} registers nothing for it (definition {def:#010x}, data {data}); Halo 2's code runs"),
            Why::NoNative(m) => {
                write!(f, "{cap} {want}: {m} hosts it and no native step is registered (definition {def:#010x}); Halo 2's code runs")
            }
            Why::Apart => write!(f, "{cap} {want}: the definition {def:#010x} carries {data}'s data; Halo 2's code runs"),
            Why::Refused => write!(
                f,
                "{cap} {want}: the definition {def:#010x} carries {data}'s data and the match's movement model does not enable it; Halo 2's code runs"
            ),
        }
    }
}

static GAPS: Mutex<BTreeSet<Gap>> = Mutex::new(BTreeSet::new());

/// Records and logs (once per seam, definition and words) that the
/// definition has no bridge. A logged line, not a panic: it is content or
/// an unregistered game, not unported code.
pub fn note_gap(capability: Capability, missing: Missing, definition: u32) {
    let gap = Gap { capability, missing, definition };
    if GAPS.lock().unwrap_or_else(|e| e.into_inner()).insert(gap) {
        logging::log_once!(error, target: "gap", key: format_args!("{} {missing:?} {definition:#x}", capability.word()), "{gap}");
    }
}

/// The seam gaps so far, in order, for `check.run`.
pub fn gaps() -> Vec<Gap> {
    GAPS.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect()
}

/// Empties the gap list: a new match ([`crate::movement::start`]).
pub fn clear_gaps() {
    GAPS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The route `registry` gives a definition `datum` of `capability`: the
/// wanted word is the match's `model` for a gated seam ([`gated`]), else
/// the data's. A gap is noted here.
pub fn route_datum<T: ?Sized>(
    registry: &Registry<T>,
    capability: Capability,
    model: MovementModel,
    datum: u32,
) -> Route<'_, T> {
    route_data(registry, capability, model, model_of(capability, datum), datum)
}

/// [`route_datum`] with the data's word given (a caller that holds the
/// definition's format itself).
pub fn route_data<T: ?Sized>(
    registry: &Registry<T>,
    capability: Capability,
    model: MovementModel,
    data: MovementModel,
    datum: u32,
) -> Route<'_, T> {
    let want = if gated(capability) { model } else { data };
    let route = registry.route(want, data);
    if let Route::Gap(missing) = route {
        note_gap(capability, missing, datum);
    }
    route
}

/// The step [`route_datum`] gives, with its word; `None` for the native
/// update, nothing, or a gap (noted).
pub fn step_of<T: ?Sized>(
    registry: &Registry<T>,
    capability: Capability,
    model: MovementModel,
    datum: u32,
) -> Option<(MovementModel, &T)> {
    match route_datum(registry, capability, model, datum) {
        Route::Step(m, s) => Some((m, s)),
        Route::Native(_) | Route::Off | Route::Gap(_) => None,
    }
}

/// [`step_of`] with the data's word given ([`route_data`]).
pub fn step_of_data<T: ?Sized>(
    registry: &Registry<T>,
    capability: Capability,
    model: MovementModel,
    data: MovementModel,
    datum: u32,
) -> Option<(MovementModel, &T)> {
    match route_data(registry, capability, model, data, datum) {
        Route::Step(m, s) => Some((m, s)),
        Route::Native(_) | Route::Off | Route::Gap(_) => None,
    }
}

/// The home word of a format ([`MovementModel::of_format`]).
pub fn home(format: TagFormat) -> MovementModel {
    MovementModel::of_format(format)
}

/// The route table every seam's registry is tested against: the entries
/// the wanted word (Halo 1) and the data's word (Halo 3, or Halo 1 again
/// when `same`) registered, beside Halo 2's native entry, which a host
/// resolves to. `S` a step, `N` native, `O` nothing, `G` a gap; `-` is
/// nothing registered.
#[cfg(test)]
const TABLE: [(&str, &str, bool, char); 30] = [
    // want, data, same word: route
    ("-", "-", false, 'G'), ("-", "step", false, 'G'), ("-", "native", false, 'G'), ("-", "host", false, 'G'), ("-", "off", false, 'G'),
    ("step", "-", false, 'G'), ("step", "step", false, 'G'), ("step", "native", false, 'G'), ("step", "host", false, 'G'), ("step", "off", false, 'O'),
    ("native", "-", false, 'G'), ("native", "step", false, 'G'), ("native", "native", false, 'G'), ("native", "host", false, 'G'), ("native", "off", false, 'O'),
    ("host", "-", false, 'G'), ("host", "step", false, 'G'), ("host", "native", false, 'G'), ("host", "host", false, 'N'), ("host", "off", false, 'O'),
    ("off", "-", false, 'G'), ("off", "step", false, 'G'), ("off", "native", false, 'G'), ("off", "host", false, 'G'), ("off", "off", false, 'O'),
    ("-", "-", true, 'G'), ("step", "step", true, 'S'), ("native", "native", true, 'N'), ("host", "host", true, 'N'), ("off", "off", true, 'O'),
];

/// Runs [`TABLE`] on a registry of `T`, with `make` the seam's fake step.
#[cfg(test)]
pub(crate) fn check_table<T: ?Sized>(capability: Capability, make: impl Fn() -> Arc<T>) {
    use MovementModel::{Halo1, Halo2, Halo3};
    let entry = |k: &str| match k {
        "step" => Some(Entry::Step(make())),
        "native" => Some(Entry::Native),
        "host" => Some(Entry::Host),
        "off" => Some(Entry::Off),
        _ => None,
    };
    for (w, d, same, want_route) in TABLE {
        let (want, data) = if same { (Halo1, Halo1) } else { (Halo1, Halo3) };
        let mut r = Registry::<T>::default();
        r.insert(Halo2, Entry::Native);
        if let Some(e) = entry(w) {
            r.insert(want, e);
        }
        if let Some(e) = entry(d) {
            r.insert(data, e);
        }
        let got = match r.route(want, data) {
            Route::Step(m, _) => {
                assert_eq!(m, want);
                'S'
            }
            Route::Native(m) => {
                // Under its own word, or the native word a host resolves to.
                assert!(m == want || m == Halo2, "{m}");
                'N'
            }
            Route::Off => 'O',
            Route::Gap(_) => 'G',
        };
        assert_eq!(got, want_route, "{} want {w} data {d} same {same}", capability.word());
    }
    // With nothing registered, every route is a gap.
    let r = Registry::<T>::default();
    for want in [Halo1, Halo2, Halo3] {
        for data in [Halo1, Halo2, Halo3] {
            assert!(matches!(r.route(want, data), Route::Gap(_)), "{} empty {want} {data}", capability.word());
        }
    }
    // A host with no native word is a gap naming it.
    let mut r = Registry::<T>::default();
    r.insert(Halo1, Entry::Host);
    match r.route(Halo1, Halo1) {
        Route::Gap(m) => assert_eq!(m.why, Why::NoNative(Halo1)),
        other => panic!("{other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;

    #[test]
    fn the_route_table_holds_for_a_bare_registry() {
        check_table::<Fake>(Capability::Machines, || Arc::new(Fake));
    }

    #[test]
    fn the_seams_are_catalogue_capabilities_and_the_object_own_ones_are_not_gated() {
        for c in SEAMS {
            assert_eq!(Capability::from_word(c.word()), Some(c));
            assert!(c.chosen_by().is_none(), "{}: no axis picks a step seam", c.word());
        }
        let own: Vec<_> = SEAMS.into_iter().filter(|c| !gated(*c)).map(|c| c.word()).collect();
        assert_eq!(own, ["object.floating", "vehicle.detach", "device.machines"]);
    }

    #[test]
    fn a_gap_is_new_once_per_seam_definition_and_words() {
        let m = Missing { want: MovementModel::Halo3, data: MovementModel::Halo2, why: Why::Apart };
        let before = gaps().len();
        note_gap(Capability::Grenades, m, 0x1234_0001);
        note_gap(Capability::Grenades, m, 0x1234_0001);
        let after = gaps();
        assert!(after.len() <= before + 1);
        let g = after.iter().find(|g| g.definition == 0x1234_0001).expect("noted");
        assert!(g.to_string().starts_with("unit.grenades halo3: the definition 0x12340001 carries halo2's data"));
    }
}
