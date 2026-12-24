//! Entry overrides and generated continuations are separate contracts. A
//! resolved handler owns its adapter, so Runtime drops its table lock before
//! invocation, including handlers which change dispatch or reenter services.

mod observer;
pub use observer::ReturnObservation;

use crate::{CpuAbi, ExecCtx, GuestFault, GuestFn, TransferAbi};
use std::sync::Arc;

// Looked up on every guest transfer: FxHash rather than SipHash (the keys
// are guest addresses, not attacker-chosen).
use rustc_hash::FxHashMap as HashMap;

type SafeFn =
    dyn Fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault> + Send + Sync;

#[derive(Clone)]
pub(crate) enum Handler {
    /// A generated registry entry eligible for a direct transfer.
    Native(GuestFn),
    /// A standalone ABI handler or override. It always uses the runner.
    NativeAdapter(GuestFn),
    Rust(Arc<SafeFn>),
}

/// A resume always runs its registered original, which cannot be replaced.
/// Store it alongside the selector so a lookup does not probe both maps.
#[derive(Clone)]
struct Resume {
    handler: Handler,
    selector: u32,
    owner: u32,
}

#[derive(Clone)]
pub struct Override {
    pub name: String,
    handler: Handler,
    pub enabled: bool,
    resume_body: Option<(&'static [u32], Handler)>,
    /// The handler acts only on the context it runs on (its registers,
    /// stack and the memory that context sees). Any suspended state must
    /// be portable with the guest stack so a second executor can run it
    /// ([`Dispatch::mark_context_only`]).
    pub context_only: bool,
}

/// See [`Dispatch::set_stop_recovery`].
pub type StopRecovery = dyn Fn(&mut CpuAbi, &mut ExecCtx, TransferAbi) -> TransferAbi + Send + Sync;

pub(crate) type EntryFallback = dyn Fn(u32) -> Option<Handler> + Send + Sync;

#[derive(Default)]
pub struct Dispatch {
    plan_data: Option<Arc<dyn std::any::Any + Send + Sync>>,
    generated: HashMap<u32, Handler>,
    overrides: HashMap<u32, Override>,
    // Byte-checked Rust bodies exposed to the hook plan in place of
    // omitted image entries. Their continuations belong to these bodies
    // even after a hook chain has occupied the entry.
    native_originals: HashMap<u32, Override>,
    resumes: HashMap<u32, Resume>,
    /// Resume PCs a raw implementation owns, to the override that owns
    /// them ([`Dispatch::implement_resumes`]). Kept apart from `resumes` so
    /// the owner wins however the generated resume row and the
    /// implementation were registered in relation to each other.
    native_resumes: HashMap<u32, u32>,
    stop_recovery: Option<Arc<StopRecovery>>,
    entry_fallback: Option<Arc<EntryFallback>>,
    /// The features of the generated modules registered, OR-ed, and
    /// whether there are any (`register_generated_module`).
    pub(crate) module_features: u32,
    pub(crate) modules: usize,
    /// The rows of the module registered with an entry table (at most one:
    /// `generated::FEATURE_ENTRY_TABLE`), from which the runtime keeps its
    /// [`Live`](crate::direct::Live) table.
    entry_table: Option<Arc<crate::direct::EntryTable>>,
    /// The flat module's fixup table (`generated::FEATURE_FLAT_RAM`, only
    /// on the entry-table module), registered with `hostfault` while any
    /// dispatch holding it lives.
    flat_fixups: Option<Arc<hostfault::Table>>,
    /// The module's left-out code (docs/recompiler/emit/lift-pruning.md), if the
    /// lift left any out ([`Dispatch::set_pruned`]).
    pruned: Option<Arc<crate::pruned::Pruned>>,
    /// Entries whose entries are counted ([`crate::entry_count`]): their
    /// entry-table elements hold the host-call thunk so direct calls reach
    /// the runner.
    watched_entries: std::collections::HashSet<u32>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RegistrationError {
    #[error("handler ABI version {0} does not match runtime ABI")]
    AbiVersion(u32),
    #[error("resume owner {0:#010x} has no generated original")]
    MissingOwner(u32),
    #[error("generated handler already registered at {0:#010x}")]
    DuplicateGenerated(u32),
    #[error("resume already registered at {0:#010x}")]
    DuplicateResume(u32),
    /// The module's own probe or its table header disagrees with the runtime.
    #[error("generated module ABI: probe {probe}, table {table}, runtime {runtime}")]
    ModuleAbiVersion {
        probe: u32,
        table: u32,
        runtime: u32,
    },
    /// The module asks for features this runtime does not implement.
    #[error("generated module features {0:#x} are unknown to this runtime")]
    UnknownFeatures(u32),
    /// The block clock counts through accounting's plumbing: a module with
    /// `FEATURE_BLOCK_CLOCK` and not `FEATURE_ACCOUNTING` is malformed.
    #[error("generated module features {0:#x}: the block clock needs accounting")]
    BlockClockWithoutAccounting(u32),
    /// One dispatch runs one clock: a module whose clock (block or access)
    /// differs from a module already registered is refused.
    #[error("generated module features {module:#x}: its clock differs from the registered modules' ({registered:#x})")]
    MixedClock { module: u32, registered: u32 },
    /// Modules that keep different floating-point exception flags exact
    /// (`FEATURE_SSE_FLAGS_UNREAD`, `FEATURE_X87_FLAGS_UNREAD`) leave
    /// different state from the same guest code: one dispatch runs one
    /// choice.
    #[error("generated module features {module:#x}: its FP flag forms differ from the registered modules' ({registered:#x})")]
    MixedFpFlags { module: u32, registered: u32 },
    /// A table pointer is null while its count is not zero.
    #[error("generated module {0} table is null with a non-zero count")]
    NullTable(ModuleTable),
    /// The row after the last counted one is not the zero terminator, so the
    /// count and the table disagree.
    #[error("generated module {0} table has no zero row after its count")]
    MissingTerminator(ModuleTable),
    /// One row is unusable; nothing from the module was registered.
    #[error("generated module {table} row {index}: {error}")]
    ModuleRow {
        table: ModuleTable,
        index: usize,
        error: Box<RegistrationError>,
    },
    #[error("entry {addr:#010x} has unknown kind {kind}")]
    EntryKind { addr: u32, kind: u32 },
    #[error("entry {0:#010x} has a null handler or version probe")]
    NullEntry(u32),
    #[error("address zero cannot be registered")]
    ZeroAddress,
    #[error("resume owner {0:#010x} is not a function entry (kind 0) of this module")]
    OwnerNotFunction(u32),
    /// A direct-call module without the entry table its calls look in: an
    /// image built before it. Rebuild the image.
    #[error("generated module makes direct calls but has no entry table: rebuild the image")]
    DirectCallsWithoutEntryTable,
    /// A direct-call module from before host calls in place
    /// ([`FEATURE_HOST_CALLS`](crate::generated::FEATURE_HOST_CALLS)): its
    /// direct-call block has another layout. Rebuild the image.
    #[error("generated module makes direct calls without host calls in place: rebuild the image")]
    DirectCallsWithoutHostCalls,
    /// A second module with an entry table; a runtime keeps one.
    #[error("a generated module with an entry table is already registered")]
    SecondEntryTable,
    /// A flat-RAM module needs the entry-table layout its fixup bounds
    /// follow ([`FEATURE_FLAT_RAM`](crate::generated::FEATURE_FLAT_RAM)).
    #[error("generated module uses flat RAM but has no entry table: rebuild the image")]
    FlatRamWithoutEntryTable,
    /// A flat-RAM module on a host with no flat RAM window (only macOS and
    /// x86-64 Linux have one). Rebuild the image without `H2_FLAT_RAM=1`.
    #[error("generated module uses flat RAM, which this host has no window for: rebuild the image without H2_FLAT_RAM")]
    FlatRamUnsupported,
    /// A flat-RAM module's fixup table is malformed, or two of its rows
    /// name one instruction with different landings.
    #[error("generated module fixup table: {0}")]
    FixupTable(hostfault::Error),
    /// The module's entry table does not match its entry rows.
    #[error("generated module entry table: {0}")]
    EntryTable(String),
}

/// Which table of an `H2GenModule` a registration error refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleTable {
    Entries,
    Resumes,
}
impl std::fmt::Display for ModuleTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Entries => "entry",
            Self::Resumes => "resume",
        })
    }
}

impl Dispatch {
    /// Native feature callbacks belonging to this dispatch plan. Forked
    /// render contexts inherit the plan alongside its handlers.
    pub fn set_plan_data<T: Send + Sync + 'static>(&mut self, value: Arc<T>) {
        self.plan_data = Some(value);
    }

    pub fn plan_data<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.plan_data.as_ref()?.clone().downcast().ok()
    }

    pub(crate) fn register_generated_handler(
        &mut self,
        addr: u32,
        handler: Handler,
    ) -> Result<(), RegistrationError> {
        if self.generated.contains_key(&addr) {
            return Err(RegistrationError::DuplicateGenerated(addr));
        }
        self.generated.insert(addr, handler);
        Ok(())
    }
    /// A Rust function in generated code's place at `addr`: it is the
    /// "original" there (overrides displace it, `resolve_original` finds
    /// it) and an owner for [`register_resume`](Self::register_resume),
    /// which hands it the resume's `start_pc` as the selector. For
    /// synthetic fixtures whose state must live in guest memory and
    /// registers only, as generated code's does.
    pub fn register_generated_rust<F>(&mut self, addr: u32, f: F) -> Result<(), RegistrationError>
    where
        F: Fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>
            + Send
            + Sync
            + 'static,
    {
        self.register_generated_handler(addr, Handler::Rust(Arc::new(f)))
    }
    pub(crate) fn register_override_handler(
        &mut self,
        addr: u32,
        name: String,
        handler: Handler,
    ) -> Option<Override> {
        self.overrides.insert(
            addr,
            Override {
                name,
                handler,
                enabled: true,
                resume_body: None,
                context_only: false,
            },
        )
    }

    /// Marks the override at `addr` as acting only on the context it runs
    /// on: a [second executor](crate::executor) keeps it whatever its
    /// `allow` says. False when nothing overrides `addr`. Registering a new
    /// override at `addr` clears the mark.
    pub fn mark_context_only(&mut self, addr: u32) -> bool {
        match self.overrides.get_mut(&addr) {
            Some(o) => {
                o.context_only = true;
                true
            }
            None => false,
        }
    }

    /// Whether the override at `addr` is [marked](Self::mark_context_only).
    pub fn is_context_only(&self, addr: u32) -> bool {
        self.overrides.get(&addr).is_some_and(|o| o.context_only)
    }

    /// Restore a previously displaced override, returning the one it replaces.
    pub fn restore_override(&mut self, addr: u32, previous: Override) -> Option<Override> {
        self.overrides.insert(addr, previous)
    }

    /// A safe adapter owns captured state and has no FFI pointer obligations.
    pub fn register_override<F>(
        &mut self,
        addr: u32,
        name: impl Into<String>,
        f: F,
    ) -> Option<Override>
    where
        F: Fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>
            + Send
            + Sync
            + 'static,
    {
        self.register_override_handler(addr, name.into(), Handler::Rust(Arc::new(f)))
    }

    /// Time an existing override at its actual boundary, preserving enable and
    /// replacement semantics. Call once after registration (before running).
    /// Use D3d for guest API entries; Gfx for a backend submission adapter;
    /// Fallback for an interpreter entry. Generated resumes are unaffected.
    pub fn profile_override(&mut self, addr: u32, scope: crate::perf::Scope) -> bool {
        let Some(over) = self.overrides.get_mut(&addr) else {
            return false;
        };
        let handler = over.handler.clone();
        over.handler = Handler::Rust(Arc::new(move |cpu, ctx, selector| {
            Ok(ctx.measure(scope, |ctx| {
                crate::handler::execute(
                    crate::handler::Invocation::Handler(handler.clone()),
                    cpu,
                    ctx,
                    selector,
                )
            }))
        }));
        true
    }

    /// Only exact validated PCs are accepted. `start_pc` selects the owner's
    /// generated label; it is not interpreted as an address interval.
    pub fn register_resume(
        &mut self,
        pc: u32,
        owner: u32,
        start_pc: u32,
    ) -> Result<(), RegistrationError> {
        let handler = self
            .resolve_original(owner)
            .ok_or(RegistrationError::MissingOwner(owner))?;
        match self.resumes.entry(pc) {
            std::collections::hash_map::Entry::Occupied(_) => {
                Err(RegistrationError::DuplicateResume(pc))
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(Resume {
                    handler,
                    selector: start_pc,
                    owner,
                });
                Ok(())
            }
        }
    }
    /// Let a stack-resident implementation receive returns at the original
    /// call sites. Entry observers must run only at entry, so these invoke
    /// the body directly. A disabled or replaced override uses the original
    /// resume. Never create a selector the generated image did not export.
    pub fn implement_resumes<F>(&mut self, owner: u32, sites: &'static [u32], body: F)
    where
        F: Fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>
            + Send + Sync + 'static,
    {
        let Some(entry) = self.overrides.get_mut(&owner) else { return };
        entry.resume_body = Some((sites, Handler::Rust(Arc::new(body))));
        for &pc in sites {
            self.native_resumes.insert(pc, owner);
        }
    }

    pub fn set_enabled(&mut self, addr: u32, enabled: bool) -> bool {
        self.overrides
            .get_mut(&addr)
            .map(|o| o.enabled = enabled)
            .is_some()
    }
    /// Give an installed callback the original slot, so a hook chain can
    /// wrap it. Only the installer that knows its name may hand it over.
    /// A chain can move to another executor, so it may capture only a
    /// context-only body. Leave image handlers and other overrides alone.
    pub fn expose_native_original(&mut self, addr: u32, name: &str) -> bool {
        if self.has_generated(addr)
            || self.native_originals.contains_key(&addr)
            || !self.overrides.get(&addr).is_some_and(|o| o.enabled && o.context_only && o.name == name)
        {
            return false;
        }
        let body = self.overrides.remove(&addr).expect("checked above");
        self.native_originals.insert(addr, body);
        true
    }

    /// The enabled override at `addr` as a handler another override can
    /// call, so a second hook on a function can run the first instead of
    /// displacing it (`None` when there is none). Invoke it with `addr` as
    /// the selector, as the dispatcher would.
    pub fn override_handler(&self, addr: u32) -> Option<crate::handler::OriginalHandler> {
        self.overrides
            .get(&addr)
            .filter(|o| o.enabled)
            .map(|o| crate::handler::OriginalHandler(o.handler.clone()))
    }
    pub fn override_name(&self, addr: u32) -> Option<&str> {
        self.overrides.get(&addr).map(|o| o.name.as_str())
    }
    pub(crate) fn resolve(&self, addr: u32) -> Option<Handler> {
        self.overrides
            .get(&addr)
            .filter(|o| o.enabled)
            .map(|o| o.handler.clone())
            .or_else(|| self.hook_original(addr))
    }
    /// Install what the runner does when a
    /// generated handler hands it a STOP: it calls `f` with the CPU as the
    /// handler left it and the STOP, and carries on with the transfer `f`
    /// returns (the same STOP to stop after all). A STOP from a handler
    /// invoked directly by another (direct calls) reaches the runner too,
    /// handed up unchanged, so one hook sees every generated STOP while
    /// each generated handler stays registered as itself. Rust overrides'
    /// STOPs are not passed to it. Without one, a STOP stops.
    pub fn set_stop_recovery<F>(&mut self, f: F)
    where
        F: Fn(&mut CpuAbi, &mut ExecCtx, TransferAbi) -> TransferAbi + Send + Sync + 'static,
    {
        self.stop_recovery = Some(Arc::new(f));
    }
    /// The features of every generated module registered, OR-ed
    /// (`crate::generated::FEATURE_*`); 0 before the first.
    pub fn module_features(&self) -> u32 {
        self.module_features
    }
    /// Remove the [`set_stop_recovery`](Self::set_stop_recovery) hook.
    pub fn clear_stop_recovery(&mut self) {
        self.stop_recovery = None;
    }
    pub(crate) fn stop_recovery(&self) -> Option<Arc<StopRecovery>> {
        self.stop_recovery.clone()
    }
    /// Supply a handler for known targets with no entry or return resume.
    /// The runtime calls `matches` outside the dispatch lock, and checks
    /// execute permissions before calling the handler as for any other entry.
    /// A true result must stay valid until the dispatch generation changes.
    /// Isolated executors do not inherit this last-resort handler.
    pub fn set_entry_fallback(
        &mut self,
        matches: impl Fn(u32) -> bool + Send + Sync + 'static,
        run: impl Fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>
            + Send
            + Sync
            + 'static,
    ) {
        let handler = Handler::Rust(Arc::new(run));
        self.entry_fallback = Some(Arc::new(move |pc| matches(pc).then(|| handler.clone())));
    }

    pub(crate) fn entry_fallback(&self) -> Option<Arc<EntryFallback>> {
        self.entry_fallback.clone()
    }

    /// The module's pruned table: a transfer nothing resolves that lands
    /// in one of its ranges stops naming the replaced entry, and the entry
    /// fallback is never asked about it (docs/recompiler/emit/lift-pruning.md,
    /// "Boot safety"). An empty table is none.
    pub fn set_pruned(&mut self, pruned: crate::pruned::Pruned) {
        self.pruned = (!pruned.is_empty()).then(|| Arc::new(pruned));
    }

    /// The left-out range holding `pc`, if any.
    pub fn pruned_at(&self, pc: u32) -> Option<crate::pruned::Hit> {
        self.pruned.as_ref()?.at(pc)
    }

    /// A copy for a second executor ([`crate::executor`]): the generated
    /// handlers, resumes and stop recovery hook as they are, and each
    /// override, enabled or not, kept where it is
    /// [context-only](Self::mark_context_only) or `keep(addr, name)` says so,
    /// and otherwise replaced by `refuse(addr, name)` (enabled).
    pub(crate) fn fork(
        &self,
        context_only: bool,
        keep: impl Fn(u32, &str) -> bool,
        refuse: impl Fn(u32, &str) -> Handler,
    ) -> Dispatch {
        let copy = |entries: &HashMap<u32, Override>| entries
            .iter()
            .map(|(&addr, o)| {
                let o = if (context_only && o.context_only) || keep(addr, &o.name) {
                    o.clone()
                } else {
                    Override {
                        name: o.name.clone(),
                        handler: refuse(addr, &o.name),
                        enabled: true,
                        // A refused owner refuses its sites too: a return
                        // there must stop by name, not run the original's
                        // continuation.
                        resume_body: o
                            .resume_body
                            .as_ref()
                            .map(|(sites, _)| (*sites, refuse(addr, &o.name))),
                        context_only: false,
                    }
                };
                (addr, o)
            })
            .collect();
        Dispatch {
            plan_data: self.plan_data.clone(),
            generated: self.generated.clone(),
            overrides: copy(&self.overrides),
            native_originals: copy(&self.native_originals),
            resumes: self.resumes.clone(),
            native_resumes: self.native_resumes.clone(),
            stop_recovery: self.stop_recovery.clone(),
            entry_fallback: None,
            // The same handlers, so the same clock.
            module_features: self.module_features,
            modules: self.modules,
            entry_table: self.entry_table.clone(),
            flat_fixups: self.flat_fixups.clone(),
            pruned: self.pruned.clone(),
            watched_entries: self.watched_entries.clone(),
        }
    }
    /// Use the title's generated functions in an isolated executor. HLE-only
    /// imports keep their refusal handlers. Context-only implementations can
    /// run against the private memory exactly as on the main executor.
    pub fn prefer_generated(&mut self) {
        for (addr, entry) in &mut self.overrides {
            if self.generated.contains_key(addr) && !entry.context_only {
                entry.enabled = false;
            }
        }
    }

    /// The addresses an enabled override takes, which no direct call may
    /// skip.
    pub(crate) fn enabled_overrides(&self) -> impl Iterator<Item = u32> + '_ {
        self.overrides
            .iter()
            .filter(|(_, o)| o.enabled)
            .map(|(&a, _)| a)
    }
    /// Count entries to `addrs` too ([`crate::entry_count`]).
    pub fn watch_entries(&mut self, addrs: impl IntoIterator<Item = u32>) {
        self.watched_entries.extend(addrs);
    }
    /// Stop counting every entry.
    pub fn clear_watched_entries(&mut self) {
        self.watched_entries.clear();
    }
    pub(crate) fn watched_entries(&self) -> impl Iterator<Item = u32> + '_ {
        self.watched_entries.iter().copied()
    }
    /// The lifted function entries (generated handlers) within any of
    /// `ranges` (`[start, end)`), ascending.
    pub fn lifted_entries_in(&self, ranges: &[(u32, u32)]) -> Vec<u32> {
        let mut v: Vec<u32> = self
            .generated
            .keys()
            .copied()
            .filter(|a| ranges.iter().any(|&(s, e)| (s..e).contains(a)))
            .collect();
        v.sort_unstable();
        v
    }
    /// The entry-table module's rows, if one is registered.
    pub(crate) fn entry_table(&self) -> Option<&Arc<crate::direct::EntryTable>> {
        self.entry_table.as_ref()
    }
    /// The entry table of a module registered entry by entry
    /// ([`register_generated_rust`](Self::register_generated_rust)) whose
    /// handlers make direct calls by entry index (the wasm tier's lifted
    /// module, `wasmgen_abi::direct`): `rows` in the module's order, row
    /// `r` being entry index `r + 1`, each an address registered here and
    /// whether it is a function entry. From the next edit the runtime keeps
    /// [`Live`](crate::direct::Live) for them as for a C module's table; a
    /// function row's element is nonzero (the original's adapter) while the
    /// entry resolves to its generated handler and is lifted executable
    /// code, the host-call thunk while an override takes it, 0 otherwise.
    /// The table has no pcmap, so Rust's calls in place
    /// ([`ExecCtx::call_inline`](crate::ExecCtx::call_inline)) reach
    /// every target through the thunk. Refused when dispatch already has
    /// an entry table or a row is not registered.
    pub fn set_entry_rows(&mut self, rows: &[(u32, bool)]) -> Result<(), RegistrationError> {
        if self.entry_table.is_some() {
            return Err(RegistrationError::SecondEntryTable);
        }
        if let Some(&(addr, _)) = rows.iter().find(|(a, _)| !self.generated.contains_key(a)) {
            return Err(RegistrationError::MissingOwner(addr));
        }
        let original = crate::direct::h2rt_original as GuestFn;
        let rows = rows.iter().map(|&(a, function)| (a, function.then_some(original))).collect();
        self.set_entry_table(crate::direct::EntryTable::new(rows, std::ptr::null(), (0, 0)));
        Ok(())
    }
    pub(crate) fn set_entry_table(&mut self, table: crate::direct::EntryTable) {
        self.entry_table = Some(Arc::new(table));
    }
    /// A flat-RAM module is registered: its code reads and writes guest
    /// RAM through the window.
    pub fn flat_ram(&self) -> bool {
        self.flat_fixups.is_some()
    }
    pub(crate) fn set_flat_fixups(&mut self, table: hostfault::Table) {
        self.flat_fixups = Some(Arc::new(table));
    }

    pub fn has_generated(&self, addr: u32) -> bool {
        self.generated.contains_key(&addr)
    }
    /// A callback installer must not occupy a continuation already claimed by
    /// either the image or another native callback, even when disabled.
    pub fn resume_claimed(&self, pc: u32) -> bool {
        self.has_resume(pc) || self.native_resumes.contains_key(&pc)
    }

    /// Whether the image exports a generated continuation at this address.
    pub fn has_resume(&self, pc: u32) -> bool {
        self.resumes.contains_key(&pc)
    }
    /// Whether any generated function is registered: false on a runtime
    /// built to plan hooks (no image loaded).
    pub(crate) fn has_any_generated(&self) -> bool {
        !self.generated.is_empty()
    }
    pub(crate) fn resolve_original(&self, addr: u32) -> Option<Handler> {
        self.generated.get(&addr).cloned()
    }
    pub(crate) fn hook_original(&self, addr: u32) -> Option<Handler> {
        self.resolve_original(addr).or_else(|| self.native_originals.get(&addr).map(|o| o.handler.clone()))
    }
    /// The canonical generated handler and its image selector.
    pub(crate) fn original_resume(&self, pc: u32) -> Option<(Handler,u32)> {
        let r = self.resumes.get(&pc)?;
        Some((self.resolve_original(r.owner)?, r.selector))
    }
    pub(crate) fn resolve_resume(&self, pc: u32) -> Option<(Handler, u32, u32)> {
        if let Some(&owner) = self.native_resumes.get(&pc) {
            for o in [self.overrides.get(&owner), self.native_originals.get(&owner)].into_iter().flatten() {
                if o.enabled && let Some((sites, body)) = &o.resume_body && sites.contains(&pc) {
                    return Some((body.clone(), pc, owner));
                }
            }
        }
        let entry = self.resumes.get(&pc)?;
        Some((entry.handler.clone(), entry.selector, entry.owner))
    }
}

#[cfg(test)]
mod resume_owner_tests {
    use super::*;

    const OWNER: u32 = 0x1000;
    const SITE: u32 = 0x1010;
    const IMAGE_SELECTOR: u32 = 0x77;

    fn stop(_: &mut CpuAbi, _: &mut ExecCtx, _: u32) -> Result<TransferAbi, GuestFault> {
        Ok(TransferAbi::stop(0))
    }

    #[test]
    fn a_native_claim_is_independent_of_generated_resume_availability() {
        let mut d = Dispatch::default();
        d.register_override(OWNER, "body", stop);
        assert!(!d.resume_claimed(SITE));
        d.implement_resumes(OWNER, &[SITE], stop);
        assert!(d.resume_claimed(SITE));
        assert!(!d.has_resume(SITE));
        d.set_enabled(OWNER, false);
        assert!(d.resume_claimed(SITE));
    }

    #[test]
    fn native_original_keeps_its_resume_under_a_hook() {
        let mut d = Dispatch::default();
        d.register_override(OWNER, "body", stop);
        d.implement_resumes(OWNER, &[SITE], stop);
        assert!(!d.expose_native_original(OWNER, "body"));
        assert!(d.mark_context_only(OWNER));
        assert!(!d.expose_native_original(OWNER, "other"));
        d.set_enabled(OWNER, false);
        assert!(!d.expose_native_original(OWNER, "body"));
        d.set_enabled(OWNER, true);
        assert!(d.expose_native_original(OWNER, "body"));
        assert!(!d.has_generated(OWNER));
        assert!(d.override_name(OWNER).is_none());
        assert!(d.resolve(OWNER).is_some());
        assert!(d.register_override(OWNER, "hook", stop).is_none());
        assert!(d.hook_original(OWNER).is_some());
        assert!(!d.expose_native_original(OWNER, "hook"));
        assert!(!d.has_resume(SITE));
        assert!(d.resume_claimed(SITE));
        let (_, selector, owner) = d.resolve_resume(SITE).unwrap();
        assert_eq!((selector, owner), (SITE, OWNER));
        let copy = d.fork(false, |_, _| true, |_, _| unreachable!());
        assert!(copy.hook_original(OWNER).is_some());
        assert!(copy.resolve_resume(SITE).is_some());

        let mut image = dispatch(true);
        assert!(image.mark_context_only(OWNER));
        assert!(!image.expose_native_original(OWNER, "body"));
        assert_eq!(image.override_name(OWNER), Some("body"));
    }

    fn dispatch(resume_first: bool) -> Dispatch {
        let mut d = Dispatch::default();
        d.register_generated_rust(OWNER, stop).unwrap();
        if resume_first {
            d.register_resume(SITE, OWNER, IMAGE_SELECTOR).unwrap();
        }
        d.register_override(OWNER, "body", stop);
        d.implement_resumes(OWNER, &[SITE], stop);
        if !resume_first {
            d.register_resume(SITE, OWNER, IMAGE_SELECTOR).unwrap();
        }
        d
    }

    /// The site reaches the implementation's body, never the image's
    /// continuation (selector `IMAGE_SELECTOR`), whichever of the resume
    /// row and the implementation was registered first.
    #[test]
    fn a_raw_implementations_site_lands_in_its_body_in_either_order() {
        for resume_first in [true, false] {
            let d = dispatch(resume_first);
            let (_, selector, owner) = d.resolve_resume(SITE).unwrap();
            assert_eq!((selector, owner), (SITE, OWNER), "resume_first={resume_first}");
        }
    }

    /// With the override off, the image's continuation is the resume.
    #[test]
    fn a_disabled_owner_uses_the_image_resume() {
        let mut d = dispatch(true);
        d.set_enabled(OWNER, false);
        assert_eq!(d.resolve_resume(SITE).unwrap().1, IMAGE_SELECTOR);
    }

    /// A refused owner (a fork that may not run it) refuses its site too,
    /// instead of running the image's continuation.
    #[test]
    fn a_refused_owner_refuses_its_sites() {
        let d = dispatch(true);
        let fork = d.fork(false, |_, _| false, |_, _| Handler::Rust(Arc::new(stop)));
        let (_, selector, owner) = fork.resolve_resume(SITE).unwrap();
        assert_eq!((selector, owner), (SITE, OWNER));
    }
}

#[cfg(test)]
mod entry_watch_tests {
    use super::*;

    fn stop(_: &mut CpuAbi, _: &mut ExecCtx, _: u32) -> Result<TransferAbi, GuestFault> {
        Ok(TransferAbi::stop(0))
    }

    #[test]
    fn lifted_entries_in_ranges_are_the_generated_ones_ascending() {
        let mut d = Dispatch::default();
        for a in [0x3000, 0x1000, 0x1010, 0x2000] {
            d.register_generated_rust(a, stop).unwrap();
        }
        d.register_override(0x1005, "rust only", stop);
        assert_eq!(d.lifted_entries_in(&[(0x1000, 0x1011), (0x3000, 0x3001)]), [0x1000, 0x1010, 0x3000]);
        assert!(d.lifted_entries_in(&[]).is_empty());
        assert!(d.lifted_entries_in(&[(0x1011, 0x2000)]).is_empty());
    }

    #[test]
    fn watched_entries_are_kept_by_a_fork_and_cleared_on_request() {
        let mut d = Dispatch::default();
        d.watch_entries([0x1000, 0x1000, 0x2000]);
        let fork = d.fork(false, |_, _| true, |_, _| Handler::Rust(Arc::new(stop)));
        let mut w: Vec<u32> = fork.watched_entries().collect();
        w.sort_unstable();
        assert_eq!(w, [0x1000, 0x2000]);
        d.clear_watched_entries();
        assert_eq!(d.watched_entries().count(), 0);
    }
}
