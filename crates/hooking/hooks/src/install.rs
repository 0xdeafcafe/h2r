//! Places a [`Plan`] in the runtime's dispatch table: one override per
//! address, plus one shadow entry where something runs after the body.
//!
//! The shadow is the existing after-hook technique in one place: the chain
//! pops the caller's return address, calls the body through the shadow
//! (whose override runs the implementation or the generated original), and
//! a continuation runs the `after` hooks and observers, then returns to the
//! caller. During the body the guest stack slot holds the continuation
//! token, not the caller's address; that is the same in every run with the
//! same plan. When the call cannot be set up, the body runs alone.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use runtime::exec::OriginalHandler;
use runtime::{CpuAbi, ExecCtx, GuestFault, Runtime, TransferAbi, abi};

use crate::plan::{Chain, Plan};
use crate::{Call, Flow, Hook, ImplFn, Obs, Run};

/// The continuation that runs a chain's `after` hooks and observers when
/// the hooked function returns; named in snapshot quiescence reports, with
/// the shadow entry it called (docs/runtime/snapshot/snapshots.md).
pub const AFTER_HOOKS: &str = "feature: after hooks";

/// Tell every implementation that asked ([`HookRef::when_shared`](crate::HookRef::when_shared))
/// that its chain holds another hook besides it, at the point's own
/// address: an animation row another row calls directly
/// (`sim_bridge::sim_native`) then sends calls through its chain, so those hooks run around the body
/// as around the original. [`Plan::install`] calls it with the chains it
/// places.
pub fn guard_shared_bodies<'a>(chains: impl IntoIterator<Item = &'a Chain>) {
    for c in chains {
        let Some(shared) = c.implement.as_ref().and_then(|h| h.when_shared.as_ref()) else {
            continue;
        };
        if c.addr == c.point.base && c.hooks().count() > 1 {
            shared(c.addr);
        }
    }
}

/// What went in, and what was left out.
#[derive(Debug, Default)]
pub struct Installed {
    /// Addresses overridden by the plan (chains and shadows).
    pub placed: Vec<u32>,
    /// Hooks or features left out at install, and why.
    pub notes: Vec<String>,
    /// Features turned off at install (a required point has no generated
    /// original), with the reason.
    pub off: Vec<(&'static str, String)>,
}

impl Installed {
    /// Why `feature` was turned off at install, if it was.
    pub fn off_reason(&self, feature: &str) -> Option<&str> {
        self.off
            .iter()
            .find(|(f, _)| *f == feature)
            .map(|(_, r)| r.as_str())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum InstallError {
    /// The image has no selector at a required native continuation.
    MissingResume { point: &'static str, site: u32 },
    /// An override the plan did not place is already there.
    Occupied {
        addr: u32,
        point: &'static str,
        existing: String,
        features: Vec<&'static str>,
    },
    Map {
        addr: u32,
        error: String,
    },
    /// An always-on feature (how the game works) cannot install a point:
    /// its point has no generated original or is not what it says.
    Required { feature: &'static str, why: String },
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InstallError::MissingResume { point, site } => {
                write!(f, "{point} requires image resume {site:#010x}")
            }
            InstallError::Occupied {
                addr,
                point,
                existing,
                features,
            } => write!(
                f,
                "{point} ({addr:#010x}) is already overridden by {existing:?}, not by the plan (wanted by {})",
                features.join(", ")
            ),
            InstallError::Map { addr, error } => {
                write!(f, "mapping plan memory at {addr:#010x}: {error}")
            }
            InstallError::Required { feature, why } => {
                write!(f, "{feature} is how the game works and cannot be left out: {why}")
            }
        }
    }
}

impl std::error::Error for InstallError {}

/// The body of a chain.
#[derive(Clone)]
enum Body {
    Original(Arc<OriginalHandler>),
    Implement(Arc<ImplFn>),
}

impl Body {
    fn invoke(
        &self,
        cpu: &mut CpuAbi,
        ctx: &mut ExecCtx,
        addr: u32,
    ) -> Result<TransferAbi, GuestFault> {
        match self {
            Body::Original(o) => Ok(o.invoke(cpu, ctx, addr)),
            Body::Implement(f) => f(cpu, ctx, addr),
        }
    }
}

/// One hook with its "active" line, printed the first time it runs.
struct Link<F: ?Sized> {
    f: Arc<F>,
    name: Option<String>,
    seen: AtomicBool,
    /// The frame ledger's row for a link of the `RENDER_FRAME` chain.
    row: Option<&'static str>,
}

/// `feature_label` as a counter name: lower case, one `_` for each run of
/// other characters.
fn row_name(feature: &str, label: &str) -> String {
    let mut out = String::new();
    for c in feature.chars().chain(std::iter::once('_')).chain(label.chars()) {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_owned()
}

/// Times a link of the `RENDER_FRAME` chain into the frame ledger's hook
/// rows (docs/extensions/agent/agent-api-sim.md, "Frame rows").
fn timed<T>(row: Option<&'static str>, run: impl FnOnce() -> T) -> T {
    let Some(row) = row else { return run() };
    let at = timeline::host_clock::Instant::now();
    let out = run();
    timeline::frame_rows::hook(row, u64::try_from(at.elapsed().as_nanos()).unwrap_or(u64::MAX));
    out
}

impl<F: ?Sized> Link<F> {
    fn new(h: &Hook, f: Arc<F>) -> Arc<Self> {
        Arc::new(Link {
            f,
            name: crate::plan_verbose().then(|| {
                format!("{} {} {}:{}", h.point.name, h.kind().as_str(), h.feature, h.label)
            }),
            seen: AtomicBool::new(false),
            // Named once, when the plan installs: a few dozen strings.
            row: (h.point.name == "RENDER_FRAME")
                .then(|| &*Box::leak(row_name(h.feature, h.label).into_boxed_str())),
        })
    }
    fn announce(&self) {
        // A load first: the swap is a write, and hot points run this often.
        if let Some(name) = &self.name
            && !self.seen.load(Ordering::Relaxed)
            && !self.seen.swap(true, Ordering::Relaxed)
        {
            // The first use of each hook: a line per feature under
            // `H2_FEATURE_PLAN=1`, nothing at the default level.
            if crate::plan_verbose() {
                eprintln!("feature: {name} active");
            }
        }
    }
}

type Observers = Vec<Arc<Link<crate::ObserveFn>>>;

impl Plan {
    /// An older film keyframe restores the recorder's guest mappings.
    /// Recreate the player's private pages after the saved RAM hash is checked.
    pub fn restore_presentation_pages(&self, rt: &Runtime, installed: &Installed) -> Result<(), InstallError> {
        let mut guest = rt.memory();
        let pages = self.mappings(|a| a.presentation_only && installed.off_reason(a.feature).is_none());
        for p in pages {
            if guest.mappings().iter().any(|m| m.virtual_start == p.addr && m.len == p.len && m.permissions == p.perms) {
                continue;
            }
            guest.map_zeroed(p.addr, p.len, p.perms).map_err(|e| InstallError::Map {
                addr: p.addr,
                error: format!("{e:?}"),
            })?;
        }
        Ok(())
    }

    /// Layer a host-only observer plan over the currently installed handlers.
    /// The boot plan packs return shadows [`crate::arena::SHADOW_STRIDE`]
    /// apart on shadow pages of their own; `shadow` is one of them. Late
    /// observations use free slots on its page, preserving both the boot
    /// dispatch and guest memory until adoption.
    pub fn attach_observers(&self, rt: &Runtime, shadow: u32) -> Result<(), String> {
        use crate::arena::{PAGE, SHADOW_STRIDE};
        let shadow_page = shadow & !(PAGE - 1);
        if !self.entries.is_empty() || self.allocs.iter().any(|a| a.feature != "(plan)")
            || self.chains.values().any(|c| c.implement.is_some())
        {
            return Err("late observers cannot allocate guest memory or replace a body".into());
        }
        if let Some((_, why)) = crate::verify::mismatches(rt, self.chains.values()).into_iter().next() {
            return Err(why);
        }
        let originals = self.chains.values().map(|chain| {
            rt.resolve_original(chain.addr)
                .map(|body| (chain.clone(), body))
                .ok_or_else(|| format!("{} has no generated original", chain.point.name))
        }).collect::<Result<Vec<_>, _>>()?;
        crate::tick::table(rt).extend(self.tick_rows.clone());
        rt.edit_dispatch(|dispatch| {
            if dispatch.override_handler(shadow).is_none() {
                return Err("the boot return shadow is unavailable".into());
            }
            let mut selectors = (0..PAGE).step_by(SHADOW_STRIDE as usize).map(|off| shadow_page + off)
                .filter(|addr| dispatch.override_name(*addr).is_none());
            // Validate the entire extension before publishing its first handler.
            let mut ready = Vec::with_capacity(originals.len());
            for (mut chain, original) in originals {
                chain.shadow = if chain.needs_shadow() {
                    Some(selectors.next().ok_or("the return shadow page is full")?)
                } else {
                    None
                };
                let body = match dispatch.override_handler(chain.addr) {
                    Some(handler) => handler,
                    None if dispatch.override_name(chain.addr).is_some() => {
                        return Err(format!("the installed {} override is disabled", chain.point.name));
                    }
                    None => original,
                };
                ready.push((chain, Body::Original(Arc::new(body))));
            }
            for (chain, body) in ready {
                place(dispatch, chain, body);
            }
            let mut rows = dispatch.plan_data::<Vec<crate::render_rows::Row>>()
                .map_or_else(Vec::new, |rows| rows.as_ref().clone());
            rows.extend(self.render_rows.iter().cloned());
            dispatch.set_plan_data(Arc::new(rows));
            Ok(())
        })
    }

    /// Installs every chain, or nothing when an address is occupied.
    /// Resolves originals before taking the dispatch write lock.
    pub fn install(&self, rt: &Runtime) -> Result<Installed, InstallError> {
        let mut out = Installed::default();
        // Bodies, and the hooks a missing original leaves out.
        let mut off: Vec<(&'static str, String)> = Vec::new();
        let always_on: BTreeSet<&str> =
            self.features.iter().filter(|f| f.always_on).map(|f| f.id).collect();
        let mut bodies = Vec::new();
        // A point that is not what it says is left out like one with no
        // original, and its features with it (crate::verify).
        let wrong = crate::verify::mismatches(rt, self.chains.values());
        for chain in self.chains.values() {
            let mismatch = wrong.get(&chain.addr);
            let body = match &chain.implement {
                _ if mismatch.is_some() => None,
                Some(h) => match &h.run {
                    Run::Implement(f) => Some(Body::Implement(Arc::clone(f))),
                    _ => unreachable!("implement slot holds an implementation"),
                },
                None => rt
                    .resolve_original(chain.addr)
                    .map(|o| Body::Original(Arc::new(o))),
            };
            if body.is_none() {
                for h in chain.hooks() {
                    let why = match mismatch {
                        Some(why) => why.clone(),
                        None => format!("{} has no generated original", chain.point.name),
                    };
                    // An optional hook on a pruned original never runs; a
                    // wrong address or a required hook does, so an
                    // always-on feature refuses the plan.
                    if always_on.contains(h.feature) && (mismatch.is_some() || !h.optional) {
                        return Err(InstallError::Required { feature: h.feature, why });
                    }
                    if h.optional {
                        out.notes.push(format!(
                            "{}: {} {} dropped: {why}",
                            h.feature,
                            h.kind().as_str(),
                            h.label
                        ));
                    } else if !off.iter().any(|(f, _)| *f == h.feature) {
                        off.push((h.feature, why));
                    }
                }
            }
            bodies.push((chain, body));
        }
        let off_ids: BTreeSet<&str> = off.iter().map(|(f, _)| *f).collect();
        for (f, why) in &off {
            out.notes.push(format!("{f}: off: {why}"));
        }
        out.off = off;
        let keep = |h: &Hook| !off_ids.contains(h.feature);
        let chains: Vec<(Chain, Body)> = bodies
            .into_iter()
            .filter(|(_, body)| body.is_some())
            .filter_map(|(c, _)| {
                let mut c = c.clone();
                c.observe_before.retain(keep);
                c.before.retain(keep);
                c.after.retain(keep);
                c.observe_after.retain(keep);
                if c.implement.as_ref().is_some_and(|h| !keep(h)) {
                    c.implement = None;
                }
                c.hooks().next()?;
                let body = match &c.implement {
                    Some(Hook {
                        run: Run::Implement(f),
                        ..
                    }) => Body::Implement(Arc::clone(f)),
                    _ => Body::Original(Arc::new(rt.resolve_original(c.addr)?)),
                };
                Some((c, body))
            })
            .collect();

        // Refuse before touching anything.
        let mut occupied = None;
        rt.edit_dispatch(|d| {
            for (c, _) in &chains {
                if let Some(h) = &c.implement
                    && c.addr == c.point.base
                    // The body's own sites resolve through dispatch's
                    // native resumes; only a site that resumes the lifted
                    // continuation needs the image's row.
                    && let Some(&site) = h.generated_sites.iter().find(|&&s| !d.has_resume(s))
                {
                    occupied = Some(InstallError::MissingResume { point: c.point.name, site });
                    return;
                }
                for a in std::iter::once(c.addr).chain(c.shadow) {
                    if let Some(existing) = d.override_name(a) {
                        occupied = Some(InstallError::Occupied {
                            addr: a,
                            point: c.point.name,
                            existing: existing.to_owned(),
                            features: c.hooks().map(|h| h.feature).collect(),
                        });
                        return;
                    }
                }
            }
            for e in &self.entries {
                if let Some(existing) = d.override_name(e.addr) {
                    occupied = Some(InstallError::Occupied {
                        addr: e.addr,
                        point: e.label,
                        existing: existing.to_owned(),
                        features: vec![e.feature],
                    });
                    return;
                }
            }
        });
        if let Some(e) = occupied {
            return Err(e);
        }
        {
            let mut mem = rt.memory();
            // A shared page is mapped once, when any allocation on it is
            // kept.
            let pages =
                self.mappings(|a| a.feature == "(plan)" || !off_ids.contains(a.feature));
            for m in pages {
                mem.map_zeroed(m.addr, m.len, m.perms)
                    .map_err(|e| InstallError::Map {
                        addr: m.addr,
                        error: format!("{e:?}"),
                    })?;
            }
        }
        // The rows of a feature that is off go with its hooks, entries and
        // pages: a row left in would run over memory that was never mapped.
        crate::tick::table(rt).set(self.tick_rows.iter().filter(|r| !off_ids.contains(r.feature)).cloned().collect());
        // Bodies other hooks share a point with are entered through their
        // chains, not fused past them.
        guard_shared_bodies(chains.iter().map(|(c, _)| c));
        rt.edit_dispatch(|d| {
            d.set_plan_data(Arc::new(self.render_rows.iter()
                .filter(|r| !off_ids.contains(r.feature)).cloned().collect::<Vec<_>>()));
            for (c, body) in chains {
                out.placed.push(c.addr);
                if let Some(s) = c.shadow {
                    out.placed.push(s);
                }
                place(d, c, body);
            }
            for e in self.entries.iter().filter(|e| !off_ids.contains(e.feature)) {
                out.placed.push(e.addr);
                let (run, addr) = (Arc::clone(&e.run), e.addr);
                d.register_override(
                    addr,
                    format!("plan:entry:{}:{}", e.feature, e.label),
                    move |cpu, ctx, _| crate::entry::start(&*run, cpu, ctx, addr),
                );
            }
        });
        Ok(out)
    }
}

fn observers(hooks: &[Hook]) -> Observers {
    hooks
        .iter()
        .map(|h| match &h.run {
            Run::ObserveBefore(f) | Run::ObserveAfter(f) => Link::new(h, Arc::clone(f)),
            _ => unreachable!("observer slot"),
        })
        .collect()
}

fn place(d: &mut runtime::Dispatch, c: Chain, body: Body) {
    let (addr, point) = (c.addr, c.point);
    let context_only = c.render_thread().is_ok();
    let observe_before = observers(&c.observe_before);
    let observe_after = Arc::new(observers(&c.observe_after));
    let before: Vec<_> = c
        .before
        .iter()
        .map(|h| match &h.run {
            Run::Before(f) => Link::new(h, Arc::clone(f)),
            _ => unreachable!("before slot"),
        })
        .collect();
    let mut after: Vec<_> = c
        .after
        .iter()
        .map(|h| match &h.run {
            Run::After(f) => Link::new(h, Arc::clone(f)),
            _ => unreachable!("after slot"),
        })
        .collect();
    after.reverse();
    let after = Arc::new(after);
    let implement = c.implement.as_ref().map(|h| Link::new(h, Arc::new(())));
    let name = c.override_name();
    if let Some(shadow) = c.shadow {
        let body = body.clone();
        let implement = implement.clone();
        d.register_override(shadow, format!("{name}:body"), move |cpu, ctx, _| {
            if let Some(l) = &implement {
                l.announce();
            }
            body.invoke(cpu, ctx, addr)
        });
    }
    let native_resumes = c.implement.as_ref().and_then(|hook| {
        match &hook.run {
            Run::Implement(f) if addr == point.base && !hook.resume_sites.is_empty() => {
                Some((hook.resume_sites, Arc::clone(f)))
            }
            _ => None,
        }
    });
    let shadow = c.shadow;
    d.register_override(addr, name, move |cpu, ctx, _| {
        for o in &observe_before {
            o.announce();
            timed(o.row, || {
                (o.f)(&Obs {
                    thread_id: ctx.thread_id,
                    cpu,
                    runtime: ctx.runtime(),
                    addr,
                    point,
                })
            });
        }
        for b in &before {
            b.announce();
            let flow = timed(b.row, || {
                (b.f)(&mut Call {
                    cpu,
                    ctx,
                    addr,
                    point,
                })
            })?;
            if let Flow::Return(t) = flow {
                return Ok(t);
            }
        }
        let Some(shadow) = shadow else {
            if let Some(l) = &implement {
                l.announce();
            }
            return body.invoke(cpu, ctx, addr);
        };
        let rt = Arc::clone(ctx.runtime());
        // One guard reads the return address and sets up the call; it is
        // gone before the body runs (a fallback below included).
        let mem = rt.memory();
        let Ok(return_pc) = mem.u32(cpu.esp) else {
            drop(mem);
            return body.invoke(cpu, ctx, addr);
        };
        cpu.esp = cpu.esp.wrapping_add(4);
        let (after, observe_after) = (Arc::clone(&after), Arc::clone(&observe_after));
        let transfer = {
            let mut mem = mem;
            ctx.call_guest_named(cpu, &mut mem, shadow, AFTER_HOOKS, move |cpu, ctx| {
                for a in after.iter() {
                    a.announce();
                    timed(a.row, || {
                        (a.f)(&mut Call {
                            cpu,
                            ctx,
                            addr,
                            point,
                        })
                    })?;
                }
                for o in observe_after.iter() {
                    o.announce();
                    timed(o.row, || {
                        (o.f)(&Obs {
                            thread_id: ctx.thread_id,
                            cpu,
                            runtime: ctx.runtime(),
                            addr,
                            point,
                        })
                    });
                }
                Ok(TransferAbi::ret(return_pc))
            })
        };
        match transfer {
            Ok(t) if t.kind != abi::FAULT => Ok(t),
            _ => {
                cpu.esp = cpu.esp.wrapping_sub(4);
                body.invoke(cpu, ctx, addr)
            }
        }
    });
    if let Some((sites, f)) = native_resumes {
        d.implement_resumes(addr, sites, move |cpu, ctx, pc| f(cpu, ctx, pc));
    }
    if context_only {
        d.mark_context_only(addr);
    }
}

#[cfg(test)]
mod row_tests {
    use super::*;

    #[test]
    fn a_hook_row_is_the_feature_and_label_in_snake_case() {
        assert_eq!(row_name("flare-store", "enter the render's flare state"), "flare_store_enter_the_render_s_flare_state");
        assert_eq!(row_name("map-slots", "drop outdated map slots"), "map_slots_drop_outdated_map_slots");
        assert_eq!(row_name("a", "B  c!"), "a_b_c");
    }

    #[test]
    fn only_a_timed_link_charges_the_ledger() {
        let _ = timeline::frame_rows::drain();
        assert_eq!(timed(None, || 7), 7);
        assert!(timeline::frame_rows::drain().named.is_empty());
        assert_eq!(timed(Some("row_tests_probe"), || 8), 8);
        let d = timeline::frame_rows::drain();
        assert_eq!(d.named.len(), 1);
        assert_eq!(d.named[0].1, "row_tests_probe");
    }
}
