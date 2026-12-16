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
//!   not have: the store first, then Live by full hash.
//!
//! [`install`] opens the store at boot, ports the saves off the game thread
//! and adds the start hook ([`FEATURE`]). [`refresh_live`] (from the
//! variant list's load) asks Live for the player's game types and
//! their presets' files on a thread of its own (in the browser, a
//! [`Refresh`] stepped between frames); the next load lists them. With no data root the store
//! is in memory and nothing is ported.

pub mod bundle;
pub mod inject;
pub mod port;
pub mod store;
pub mod suggest;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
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
/// How long a host's game start waits for a script from Live (as a guest's
/// start waits for its host's options, `variant_ext::HOST_WAIT`).
pub const START_WAIT: Duration = Duration::from_millis(1500);

static STORE: OnceLock<Arc<Mutex<Store>>> = OnceLock::new();
static LIVE: OnceLock<Arc<live_hle::Hle>> = OnceLock::new();
static REFRESHING: AtomicBool = AtomicBool::new(false);

/// The run's store: the one [`install`] opened, else an empty one in
/// memory.
pub fn store() -> Arc<Mutex<Store>> {
    Arc::clone(STORE.get_or_init(|| Arc::new(Mutex::new(Store::in_memory()))))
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
/// adds the start hook. Says why when the hook is left out.
pub fn install(registry: &mut hooks::Registry, boot: Boot) -> anyhow::Result<bool> {
    if let Some(h) = &boot.live {
        let _ = LIVE.set(Arc::clone(h));
    }
    // The Live map variants are fetched into the same data root.
    crate::map_variants_live::install(&boot.data_root, boot.live.as_ref());
    // A host with no data root (the browser) keeps the store in memory and
    // has no saves to port.
    if boot.data_root.as_os_str().is_empty() {
        logging::debug!(target: "game_variants", "no data root: the store is in memory and no saves are ported");
        if STORE.set(Arc::new(Mutex::new(Store::in_memory()))).is_err() {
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
    let shared = Arc::new(Mutex::new(opened));
    if STORE.set(Arc::clone(&shared)).is_err() {
        logging::debug_once!(target: "game_variants", "a store was already open; this one is not used");
    }
    // The saved variants are ported by `h2 import` ([`port::port_for_import`],
    // docs/apps/cli/import.md, "Finishing"); the store opened above holds what
    // it ported. Nothing is ported at launch.
    registry
        .add(&StartHook)
        .map_err(|e| anyhow::anyhow!("{FEATURE}: {e}"))
}

/// Asks Live for the signed-in player's game types and the presets of each
/// the store does not hold as last published, on a thread of its own; one
/// at a time. Offline or signed out it logs why and the store keeps what it
/// had.
pub fn refresh_live() {
    let Some(hle) = LIVE.get().cloned() else {
        return;
    };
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
/// preset's `.h2variant` file by game type hash and preset name
/// (`Hle::fetch_preset_variant`). Each read waits its budget
/// ([`LIST_WAIT`], [`FILE_WAIT`]). Never holds the store over a network
/// wait.
///
/// Once the list is in, the game types it no longer names leave the store
/// ([`Store::keep_live`]). A game type whose `position` is the one the
/// store's copy was fetched at is not fetched again; another has each of
/// its presets fetched and is put whole ([`Store::put_live`]). A preset
/// Live no longer has (`NotFound`) or whose file does not hold to the
/// format is left out; any other failure leaves the game type as the store
/// had it, for the next refresh to fetch.
pub fn refresh_from(
    to: &Mutex<Store>,
    list: impl Fn(Duration) -> Result<Vec<ScriptSummary>, FetchError>,
    fetch: impl Fn(&str, &str, Duration) -> Result<Vec<u8>, FetchError>,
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
        fetch: impl Fn(&str, &str, Duration) -> Result<Vec<u8>, FetchError>,
    ) -> bool {
        self.run(to, list, fetch)
    }

    fn run(
        &mut self,
        to: &Mutex<Store>,
        list: impl Fn(Duration) -> Result<Vec<ScriptSummary>, FetchError>,
        fetch: impl Fn(&str, &str, Duration) -> Result<Vec<u8>, FetchError>,
    ) -> bool {
        if self.types.is_none() {
            match list(self.wait(LIST_WAIT)) {
                Ok(listed) => {
                    self.asked = None;
                    self.types = Some(self.to_fetch(to, listed));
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
            while let Some(name) = t.presets.get(self.preset) {
                match fetch(&t.hash, name, self.wait(FILE_WAIT)) {
                    Err(FetchError::Timeout(_)) if self.waiting(FILE_WAIT) => return false,
                    got => {
                        let got = got.map_err(|why| self.given_up(why, FILE_WAIT));
                        self.asked = None;
                        match got {
                            Ok(bytes) => match preset_bundle(&bytes, &h) {
                                Ok(b) => self.got.push(b),
                                Err(why) => logging::info!(
                                    target: "game_variants", "{} preset {name:?} left out: {why}", t.name
                                ),
                            },
                            Err(FetchError::NotFound) => logging::info!(
                                target: "game_variants", "{} preset {name:?} is gone from Live", t.name
                            ),
                            Err(why) => {
                                logging::info!(
                                    target: "game_variants",
                                    "{} preset {name:?}: {why}; the game type is fetched again next time",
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
    fn to_fetch(&mut self, to: &Mutex<Store>, listed: Vec<ScriptSummary>) -> Vec<(Sha256, ScriptSummary)> {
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
/// store's, then Live's by the full hash the store names for the record's
/// prefix ([`Store::know_hash`]). The Live fetch is made with
/// no guest memory held ([`GameScripts::prefetch`], from the start hook
/// before the runtime starts); the runtime only reads its outcome
/// ([`GameScripts::fetched`]), so its start never waits on the network.
pub struct GameScripts {
    pub store: Arc<Mutex<Store>>,
    pub hle: Option<Arc<live_hle::Hle>>,
    /// The last prefetch: its prefix and why it has no blob.
    last: Mutex<Option<([u8; 8], String)>>,
    /// The fetch (tests pass a fake).
    fetch: Box<dyn Fn(&str, Duration) -> Result<Vec<u8>, String> + Send + Sync>,
}

impl GameScripts {
    /// Over the run's store and Live client.
    pub fn in_game(hle: Option<Arc<live_hle::Hle>>) -> Self {
        let h = hle.clone();
        Self::new(
            store(),
            hle,
            Box::new(move |hash: &str, wait: Duration| match &h {
                Some(h) => h.fetch_rules_ir(hash, wait).map_err(|e| e.to_string()),
                None => Err("this machine has no Live client".into()),
            }),
        )
    }

    pub fn new(
        store: Arc<Mutex<Store>>,
        hle: Option<Arc<live_hle::Hle>>,
        fetch: Box<dyn Fn(&str, Duration) -> Result<Vec<u8>, String> + Send + Sync>,
    ) -> Self {
        Self {
            store,
            hle,
            last: Mutex::new(None),
            fetch,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The store's blob whose SHA-256 starts with `prefix`.
    pub fn local(&self, prefix: [u8; 8]) -> Option<Vec<u8>> {
        self.lock().script(prefix).map(<[u8]>::to_vec)
    }

    /// Fetches the blob for `prefix` from Live into the store, waiting at
    /// most `wait`, unless the store has it. Call with no guest memory
    /// held. A failure is kept, by name, for [`GameScripts::fetched`].
    pub fn prefetch(&self, prefix: [u8; 8], wait: Duration) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if self.local(prefix).is_some() {
            return;
        }
        let why = match self.fetch_into_store(prefix, wait) {
            Ok(()) => return,
            Err(why) => why,
        };
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some((prefix, why));
    }

    fn fetch_into_store(&self, prefix: [u8; 8], wait: Duration) -> Result<(), String> {
        let hash = self.lock().full_hash(prefix).ok_or_else(|| {
            format!(
                "no built-in script and no game variant on this machine has hash prefix {}, so its full hash is not known",
                hex(&prefix)
            )
        })?;
        let h = hash.to_string();
        let blob =
            (self.fetch)(&h, wait).map_err(|e| format!("fetching script {h} from Live: {e}"))?;
        let got = Sha256::of(&blob);
        if got != hash {
            return Err(format!("the blob Live sent for script {h} hashes to {got}"));
        }
        self.lock()
            .save_script(blob)
            .map(|_| ())
            .map_err(|e| format!("keeping script {h}: {e}"))
    }

    /// The runtime's fetch: the store's blob after a prefetch, else the
    /// prefetch's refusal. Never waits.
    pub fn fetched(&self, prefix: [u8; 8]) -> Result<Vec<u8>, String> {
        if let Some(blob) = self.local(prefix) {
            return Ok(blob);
        }
        match &*self.last.lock().unwrap_or_else(|e| e.into_inner()) {
            Some((p, why)) if *p == prefix => Err(why.clone()),
            _ => Err(format!(
                "no built-in script and no game variant on this machine has hash prefix {}, and this machine did not fetch it (a guest does not)",
                hex(&prefix)
            )),
        }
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
