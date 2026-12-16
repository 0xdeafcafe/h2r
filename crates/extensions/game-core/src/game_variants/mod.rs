//! Game variants as self-contained bundles, in the game
//! (docs/formats/rules/rules-engine.md, "Live game variants in the game";
//! docs/formats/variants/community-gametypes.md, "The merged block"):
//!
//! - [`store`]: the local store of bundles (imported `.h2variant` files, the
//!   signed-in player's Live game types' presets, ported saves) and the scripts they
//!   name, by full hash with a prefix index;
//! - [`inject`]: the store's variants in the game's variant list, beside the
//!   retail and community built-ins, and their block put on the game at its
//!   start;
//! - [`port`]: the player's saved variants ported into the store at boot;
//! - [`suggest`]: the map variants on this machine a bundle may suggest,
//!   written by [`store::Store::set_maps`];
//! - [`GameScripts`]: what the rules runtime asks for a blob the binary does
//!   not have: the store's, by hash prefix.
//!
//! [`install`] opens the store at boot, ports the saves off the game thread
//! and adds the start hook ([`FEATURE`]). [`refresh_live`] (from the
//! variant list's load) asks Live for the player's game types and
//! their presets' files on a thread of its own (in the browser, a
//! [`Refresh`] stepped between frames). The next load lists them, and
//! what lands after a load is appended in place at the next screen
//! request (`community_variants::plan_append`). With no data root the store
//! is in memory and nothing is ported.

pub mod bundle;
pub mod inject;
pub mod port;
pub mod store;
pub mod suggest;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use content_hash::Sha256;
use live_hle::game_variants::FetchError;
use live_proto::rules::ScriptSummary;

pub use store::Store;

/// Our guest page for the store variants' `(setting, value)` pairs (the
/// community variants' page is `community_variants::DATA_BASE`, the variant
/// options' `variant_options::BASE`).
pub const PAIRS_BASE: u32 = 0xa0fd_8000;
pub const PAIRS_SIZE: u32 = 0x4000;
/// The feature id of the start hook.
pub const FEATURE: &str = "game-variants";
/// How long the list of the player's Live game types may take.
pub const LIST_WAIT: Duration = Duration::from_secs(5);
/// How long one preset's file from Live may take.
pub const FILE_WAIT: Duration = Duration::from_secs(5);

static BOUND: Bound = Bound::new();
static REFRESHING: AtomicBool = AtomicBool::new(false);

/// The run's store: the one the boot's [`install`] opened, else an empty
/// one in memory.
pub fn store() -> Arc<Mutex<Store>> {
    BOUND.store()
}

/// The store and the Live client the installs bound
/// (docs/formats/rules/rules-engine-host.md, "Live game variants in the game").
/// A registry made only for its plan installs too, in the same process
/// and before the boot's: the lift's profile plans
/// (`boot::registration::profiles`, run by the image build `h2 run` does
/// first) bring a Live client of their own that never signs in, and no
/// data root. So an install with a data root (the boot's) takes the place
/// of what came before, and one without fills only what is unset (the
/// browser's, the one install it makes).
pub(crate) struct Bound {
    /// The store, and whether it is on disk.
    store: Mutex<Option<(Arc<Mutex<Store>>, bool)>>,
    live: Mutex<Option<Arc<live_hle::Hle>>>,
}

impl Bound {
    pub(crate) const fn new() -> Self {
        Self {
            store: Mutex::new(None),
            live: Mutex::new(None),
        }
    }

    /// Binds an install's store and Live client: `on_disk` (the store is
    /// under a data root) replaces both, else each is set only when unset.
    /// Whether `store` is the one bound now.
    pub(crate) fn bind(&self, store: Arc<Mutex<Store>>, live: Option<Arc<live_hle::Hle>>, on_disk: bool) -> bool {
        let mut s = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let mut l = self.live.lock().unwrap_or_else(|e| e.into_inner());
        if on_disk {
            *s = Some((Arc::clone(&store), true));
            *l = live;
            return true;
        }
        if l.is_none() {
            *l = live;
        }
        if s.is_none() {
            *s = Some((Arc::clone(&store), false));
        }
        s.as_ref().is_some_and(|(bound, _)| Arc::ptr_eq(bound, &store))
    }

    pub(crate) fn store(&self) -> Arc<Mutex<Store>> {
        let mut s = self.store.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(&s.get_or_insert_with(|| (Arc::new(Mutex::new(Store::in_memory())), false)).0)
    }

    pub(crate) fn live(&self) -> Option<Arc<live_hle::Hle>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

fn hex(bytes: &[u8]) -> String {
    bundle::hex(bytes)
}

/// What [`install`] needs.
pub struct Boot {
    /// The data root (`<data>`): the store is `<data>/game-variants`, the
    /// saves `<data>/disk/Partition1/UDATA/4D530064`.
    pub data_root: PathBuf,
    pub live: Option<Arc<live_hle::Hle>>,
}

/// Opens the store (the saved variants `h2 import` ported are in it) and
/// adds the start hook. Says why when the hook is left out. An install
/// with a data root binds its store and Live client over any before it;
/// one without, only where none is bound ([`Bound`]).
pub fn install(registry: &mut hooks::Registry, boot: Boot) -> anyhow::Result<bool> {
    // The Live map variants are fetched into the same data root.
    crate::map_variants_live::install(&boot.data_root, boot.live.as_ref());
    // Halo 2 signs in to Live from the main menu and signs out before it
    // loads the menu again, so the refresh at the variant list's load
    // never finds a player: each player sign-in refreshes too, from the
    // Live client that signed in, and the next screen request appends what
    // it fetched to the built-ins (`community_variants::plan_append`).
    if let Some(h) = &boot.live {
        let signed_in = Arc::downgrade(h);
        h.on_sign_in(Arc::new(move || {
            if let Some(h) = signed_in.upgrade() {
                on_sign_in(h);
            }
        }));
    }
    // A host with no data root (the browser) keeps the store in memory and
    // has no saves to port.
    if boot.data_root.as_os_str().is_empty() {
        logging::debug!(target: "game_variants", "no data root: the store is in memory and no saves are ported");
        if !BOUND.bind(Arc::new(Mutex::new(Store::in_memory())), boot.live.clone(), false) {
            logging::debug_once!(target: "game_variants", "a store was already open; this one is not used");
        }
        return registry
            .add(&StartHook)
            .map_err(|e| anyhow::anyhow!("{FEATURE}: {e}"));
    }
    let root = boot.data_root.join(store::DIR);
    let (opened, lines) = Store::open(&root);
    for line in lines {
        eprintln!("{line}");
    }
    logging::info!(
        target: "game_variants", "{} in the store at {}",
        opened.entries().len(),
        root.display()
    );
    BOUND.bind(Arc::new(Mutex::new(opened)), boot.live.clone(), true);
    // The saved variants are ported by `h2 import` ([`port::port_for_import`],
    // docs/apps/cli/import.md, "Finishing"); the store opened above holds what
    // it ported. Nothing is ported at launch.
    registry
        .add(&StartHook)
        .map_err(|e| anyhow::anyhow!("{FEATURE}: {e}"))
}

/// What a player's Live sign-in starts ([`live_hle::Hle::on_sign_in`]) on
/// `hle`, the client that signed in: the game types' refresh and the map
/// variants', each on a thread of its own, so the store holds them for the
/// next screen request (`community_variants::plan_append`) and load.
pub fn on_sign_in(hle: Arc<live_hle::Hle>) {
    logging::info!(target: "game_variants", "signed in to Live: fetching the player's game types and map variants");
    refresh_from_live(Arc::clone(&hle));
    crate::map_variants_live::refresh_from_live(hle);
}

/// Asks Live for the signed-in player's game types and the presets of each
/// the store does not hold as last published, on a thread of its own; one
/// at a time. Offline or signed out it logs why and the store keeps what it
/// had.
pub fn refresh_live() {
    let Some(hle) = BOUND.live() else {
        return;
    };
    refresh_from_live(hle);
}

/// [`refresh_live`] from `hle`.
pub fn refresh_from_live(hle: Arc<live_hle::Hle>) {
    if REFRESHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let to = store();
    start_refresh(hle, to);
}

/// Natively the refresh is a thread that waits for each answer.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn start_refresh(hle: Arc<live_hle::Hle>, to: Arc<Mutex<Store>>) {
    let spawned = std::thread::Builder::new()
        .name("h2-game-variants-live".into())
        .spawn(move || {
            refresh_from(
                &to,
                |w| hle.my_game_types(w),
                |h, name, w| hle.fetch_preset_variant(h, name, w),
            );
            REFRESHING.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        REFRESHING.store(false, Ordering::SeqCst);
    }
}

/// In the browser no thread can wait, and the Live reads never do: the
/// refresh is a [`Refresh`] stepped by a `background::every` job each
/// [`POLL_EVERY`], each read taking the answer the worker gave since the
/// last.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn start_refresh(hle: Arc<live_hle::Hle>, to: Arc<Mutex<Store>>) {
    let mut refresh = Refresh::default();
    let started = background::every("h2-game-variants-live", POLL_EVERY, move || {
        let done = refresh.step(
            &to,
            |w| hle.my_game_types(w),
            |h, name, w| hle.fetch_preset_variant(h, name, w),
        );
        if done {
            REFRESHING.store(false, Ordering::SeqCst);
            background::Flow::Stop
        } else {
            background::Flow::Continue
        }
    });
    if started.is_err() {
        REFRESHING.store(false, Ordering::SeqCst);
    }
}

/// How often a [`Refresh`] is stepped in the browser.
#[cfg_attr(not(all(target_arch = "wasm32", target_os = "unknown")), allow(dead_code))]
const POLL_EVERY: Duration = Duration::from_millis(100);

/// [`refresh_live`]'s body over any list and fetch (tests pass fakes):
/// `list` is the player's game types (`Hle::my_game_types`), `fetch` a
/// preset's `.h2variant` file by game type hash and preset name, or with
/// no name the game type's own variant (`Hle::fetch_preset_variant`): a
/// game type with no presets lists as its own variant, named by its
/// script. Each read waits its budget
/// ([`LIST_WAIT`], [`FILE_WAIT`]). Never holds the store over a network
/// wait.
///
/// Once the list is in, the game types it no longer names leave the store
/// ([`Store::keep_live`]). A game type whose `position` is the one the
/// store's copy was fetched at is not fetched again; another has each of
/// its presets (or its own variant) fetched and is put whole
/// ([`Store::put_live`]). A file Live no longer has (`NotFound`) or whose file does not hold to the
/// format is left out; any other failure leaves the game type as the store
/// had it, for the next refresh to fetch.
pub fn refresh_from(
    to: &Mutex<Store>,
    list: impl Fn(Duration) -> Result<Vec<ScriptSummary>, FetchError>,
    fetch: impl Fn(&str, Option<&str>, Duration) -> Result<Vec<u8>, FetchError>,
) {
    let mut r = Refresh {
        blocking: true,
        ..Default::default()
    };
    let done = r.run(to, list, fetch);
    debug_assert!(done, "a blocking refresh ends in one run");
}

/// [`refresh_from`] a step at a time, for a host whose Live reads never
/// wait (the browser, `live_hle::client::Waits::Poll`): each
/// [`Refresh::step`] reads with no wait, and a read the server has not
/// answered yet ([`FetchError::Timeout`]) is asked again at the next step,
/// until [`LIST_WAIT`] (the list) or [`FILE_WAIT`] (a preset's file) has
/// passed since it was first asked. The store gets what [`refresh_from`]
/// would put in it.
#[derive(Default)]
pub struct Refresh {
    /// The game types to fetch, once Live answered the list.
    types: Option<Vec<(Sha256, ScriptSummary)>>,
    /// How many game types the list named, and how many presets left the
    /// store for the ones it did not.
    listed: usize,
    removed: usize,
    /// The next game type to fetch, the next of its presets, and its
    /// presets fetched so far.
    next: usize,
    preset: usize,
    got: Vec<bundle::Bundle>,
    /// How many presets the store did not have.
    added: usize,
    /// When the read in flight was first asked.
    asked: Option<timeline::host_clock::Instant>,
    /// Whether each read waits its budget ([`refresh_from`]).
    blocking: bool,
}

impl Refresh {
    /// One step; whether the refresh is done.
    pub fn step(
        &mut self,
        to: &Mutex<Store>,
        list: impl Fn(Duration) -> Result<Vec<ScriptSummary>, FetchError>,
        fetch: impl Fn(&str, Option<&str>, Duration) -> Result<Vec<u8>, FetchError>,
    ) -> bool {
        self.run(to, list, fetch)
    }

    fn run(
        &mut self,
        to: &Mutex<Store>,
        list: impl Fn(Duration) -> Result<Vec<ScriptSummary>, FetchError>,
        fetch: impl Fn(&str, Option<&str>, Duration) -> Result<Vec<u8>, FetchError>,
    ) -> bool {
        if self.types.is_none() {
            match list(self.wait(LIST_WAIT)) {
                Ok(listed) => {
                    self.asked = None;
                    self.types = Some(self.prepare_fetch(to, listed));
                }
                Err(FetchError::Timeout(_)) if self.waiting(LIST_WAIT) => return false,
                Err(why) => {
                    let why = self.given_up(why, LIST_WAIT);
                    logging::info!(target: "game_variants", "no Live game types this time: {why}");
                    return true;
                }
            }
        }
        while let Some((h, t)) = self.types.as_ref().and_then(|ts| ts.get(self.next)).cloned() {
            let mut whole = true;
            // Each preset, or the game type's own variant when it has none.
            let names: Vec<Option<String>> = if t.presets.is_empty() {
                vec![None]
            } else {
                t.presets.iter().cloned().map(Some).collect()
            };
            while let Some(name) = names.get(self.preset) {
                let label = match name {
                    Some(n) => format!("preset {n:?}"),
                    None => "own variant".to_string(),
                };
                match fetch(&t.hash, name.as_deref(), self.wait(FILE_WAIT)) {
                    Err(FetchError::Timeout(_)) if self.waiting(FILE_WAIT) => return false,
                    got => {
                        let got = got.map_err(|why| self.given_up(why, FILE_WAIT));
                        self.asked = None;
                        match got {
                            Ok(bytes) => match preset_bundle(&bytes, &h) {
                                Ok(b) => self.got.push(b),
                                Err(why) => logging::info!(
                                    target: "game_variants", "{} {label} left out: {why}", t.name
                                ),
                            },
                            Err(FetchError::NotFound) => logging::info!(
                                target: "game_variants", "{} {label} is gone from Live", t.name
                            ),
                            Err(why) => {
                                logging::info!(
                                    target: "game_variants",
                                    "{} {label}: {why}; the game type is fetched again next time",
                                    t.name
                                );
                                whole = false;
                                break;
                            }
                        }
                    }
                }
                self.preset += 1;
            }
            let got = std::mem::take(&mut self.got);
            if whole {
                match to.lock().unwrap_or_else(|e| e.into_inner()).put_live(h, t.position, got) {
                    Ok(added) => self.added += added,
                    Err(why) => logging::warn!(target: "game_variants", "Live game type {} left out: {why}", t.name),
                }
            }
            self.preset = 0;
            self.next += 1;
        }
        let fetched = self.types.as_ref().map_or(0, Vec::len);
        logging::info!(
            target: "game_variants",
            "{} Live game types of this player, {fetched} fetched: {} presets new in the store, {} gone",
            self.listed, self.added, self.removed
        );
        true
    }

    /// The listed game types the store does not hold as listed, after the
    /// ones not listed left it.
    fn prepare_fetch(&mut self, to: &Mutex<Store>, listed: Vec<ScriptSummary>) -> Vec<(Sha256, ScriptSummary)> {
        self.listed = listed.len();
        let mut named = Vec::new();
        for t in listed {
            match t.hash.parse::<Sha256>() {
                Ok(h) if live_hle::game_variants::valid_hash(&t.hash) => named.push((h, t)),
                _ => logging::info!(
                    target: "game_variants", "Live game type {} left out: {:?} is not a 64-digit hash", t.name, t.hash
                ),
            }
        }
        let mut s = to.lock().unwrap_or_else(|e| e.into_inner());
        self.removed = s.keep_live(&named.iter().map(|(h, _)| *h).collect());
        named.retain(|(h, t)| s.live_position(h) != Some(t.position));
        named
    }

    /// What a read waits: its budget for [`refresh_from`], none for a step.
    fn wait(&self, budget: Duration) -> Duration {
        if self.blocking { budget } else { Duration::ZERO }
    }

    /// Whether the read in flight may still be waited for, `budget` from
    /// when it was first asked; never for [`refresh_from`], whose read
    /// waited its budget.
    fn waiting(&mut self, budget: Duration) -> bool {
        if self.blocking {
            return false;
        }
        let asked = *self.asked.get_or_insert_with(timeline::host_clock::Instant::now);
        asked.elapsed() < budget
    }

    /// A read given up on says so as [`refresh_from`]'s would.
    fn given_up(&mut self, why: FetchError, budget: Duration) -> FetchError {
        self.asked = None;
        match why {
            FetchError::Timeout(_) => FetchError::Timeout(budget.as_millis()),
            why => why,
        }
    }
}

/// A preset's file as a bundle: a whole format 2 file
/// (`Bundle::integrity`) carrying game type `h`'s IR.
fn preset_bundle(bytes: &[u8], h: &Sha256) -> Result<bundle::Bundle, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "the file is not UTF-8".to_string())?;
    let b = variants::portable::read(text).map_err(|e| e.to_string())?;
    b.integrity().map_err(|e| e.to_string())?;
    match bundle::script_hash(&b) {
        Some(got) if got == *h => Ok(b),
        got => Err(format!("it carries script {got:?}, not the game type's")),
    }
}

/// The blobs the rules runtime can have that are not built in: the
/// store's, by the record's hash prefix. A game variant carries its
/// script (an imported file, a Live preset, a ported save), so the store
/// holds the blob of every variant it lists; nothing is fetched by hash.
pub struct GameScripts {
    pub store: Arc<Mutex<Store>>,
}

impl GameScripts {
    /// Over the run's store.
    pub fn in_game() -> Self {
        Self::new(store())
    }

    pub fn new(store: Arc<Mutex<Store>>) -> Self {
        Self { store }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The store's blob whose SHA-256 starts with `prefix`.
    pub fn local(&self, prefix: [u8; 8]) -> Option<Vec<u8>> {
        self.lock().script(prefix).map(<[u8]>::to_vec)
    }

    /// The runtime's fetch: the store's blob, else why there is none.
    /// Never waits.
    pub fn fetched(&self, prefix: [u8; 8]) -> Result<Vec<u8>, String> {
        self.local(prefix).ok_or_else(|| {
            format!(
                "no built-in script and no game variant on this machine has hash prefix {}",
                hex(&prefix)
            )
        })
    }
}

/// The start hook: a variant built from one of the store's list entries
/// gets its bundle's block before the game copies the options
/// ([`inject::apply_block`]), ahead of the options' transport to guests.
pub struct StartHook;

impl hooks::Feature for StartHook {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(
            FEATURE,
            "Game variants from the store: their options and script on the game",
        )
        .doc("docs/formats/rules/rules-engine.md")
    }

    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        use hooks::Flow;
        use hooks::points::GAME_ACTIVATE;
        b.raw()
            .before(&GAME_ACTIVATE, "the store variant's block", move |c| {
                let rt = Arc::clone(c.ctx.runtime());
                let options = c.cpu.eax;
                let line = {
                    let mut mem = rt.memory();
                    if crate::skulls::options_mode(&*mem, options)
                        != Some(crate::skulls_mp::MODE_MULTIPLAYER)
                    {
                        return Ok(Flow::Continue);
                    }
                    inject::apply_block(&mut *mem, options)
                };
                if let Some(line) = line {
                    eprintln!("{line}");
                }
                Ok(Flow::Continue)
            })
            .first()
            // Halo 1's scope reset only clears its own vision states, so
            // either order is right; this one names it.
            .after_feature("h1-scope-zoom");
        // The listing the guest's list entries name goes with the guest
        // memory. The store is files on disk and the Live refresh changes
        // it; neither is the machine's, and a load does not rewind them.
        b.snapshot(hooks::SnapshotPolicy::section(inject::save_listed, |bytes, _| {
            inject::load_listed(bytes)
        }));
        Ok(())
    }
}

#[cfg(all(test, feature = "rules"))]
mod tests;
