//! The particle walk `0x00175610` answered in Rust
//! (docs/engine/native-render/objects/native-particles.md, "Walking a system's particles"):
//! with the callback `0x00224550`, [`particle_births::births`] makes the
//! walk's births and the input block's writes. The host takes the batches
//! ([`Host::accept`]), the writes go to the guest and the walk returns
//! (`ret 0x10`) without running, so the callback never feeds the D3D
//! draw. The frame's taken batches go to the host at the scene's seal
//! ([`Host::publish`]), which publishes them as GPU particle systems
//! (`native_render::particle_set`) for the frame graph's slot 9 stage.
//!
//! A refusal is a gap, logged once by name and by `prt3` tag
//! (`particle walk 0x00175610 refused: <name> (prt3 <path>)`) and counted
//! by name ([`stats`], `render.stats`' `effects.particles`): no guest walk
//! or draw is left to take the particles. A draw whose definition is
//! known not to build ([`known_refusal`]: the mirror's check, or the
//! host's kept refusal) is refused at the entry, before the model walks.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
#[cfg(not(test))]
use std::sync::Mutex;

use guest_layout::memory::GuestMemory;
use engine::particle_emission as pe;
use engine::particle_walk::{self as pw, Call};
use guest_layout::points::{Loc, Point, Sig};
use hooks::Builder;
use native_render::particle_mirror as nm;

use crate::particle_births::{self, Batch, Births, ModelBirths, ModelParticle};

/// The walk's entry: `(system, location, callback, draw)`, EDI the input
/// block, `ret 0x10`.
pub const WALK: Point = Point::new(
    "PARTICLE_WALK",
    pw::ENTRY,
    Sig::Fn {
        args: &[("system", Loc::Stack(0)), ("location", Loc::Stack(1)), ("callback", Loc::Stack(2)), ("draw", Loc::Stack(3))],
        ret: None,
        pop: POP as u16,
    },
    "docs/engine/native-render/objects/native-particles.md",
);
/// What the walk pops: its four arguments.
pub const POP: u32 = 0x10;

/// Takes a frame's batches and draws them as GPU particle systems (the
/// game: `particle_set::System`s from the `prt3` tag and its bitmap).
pub trait Host: Send + Sync {
    /// Whether every batch of one walk can be drawn: each key's system
    /// built (definition, sprites, blend, bitmap). `Err` names why not,
    /// and the walk draws nothing.
    fn accept(&self, m: &dyn GuestMemory, batches: &[Batch]) -> Result<(), &'static str>;
    /// The refusal kept this map for the system of `definition` and
    /// `bitmap` (`[draw]`, `[draw + 4]`), if one was refused: one lookup,
    /// nothing built.
    fn refused(&self, definition: u32, bitmap: u32) -> Option<&'static str>;
    /// The frame's particle-model particles (`PRTM`, callback
    /// `0x00224fd0`), in the guest's order, at the scene's seal. The
    /// default is no stage: a gap, logged once, and the particles draw as
    /// nothing; a host with a model stage takes them here.
    fn publish_models(&self, particles: Vec<ModelParticle>) {
        if !particles.is_empty() {
            crate::gap::once(
                "particle model: the frame's PRTM particles (callback 0x00224fd0) reach the seal with no model stage to draw them",
            );
        }
    }
    /// The path of the `prt3` tag whose data is at `definition`, for a
    /// refusal's log line; `None` when it is not known. Asked once a
    /// refusal name and definition.
    fn tag_name(&self, _m: &dyn GuestMemory, _definition: u32) -> Option<String> {
        None
    }
}

/// The walks since the start, for `render.stats`' `effects.particles`:
/// answered (`taken`) with their births (`particles`), and refused, by
/// refusal name (`refused`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WalkStats {
    pub taken: u64,
    pub particles: u64,
    pub refused: BTreeMap<String, u64>,
}

/// The run's walk counts and the refusals already logged, by name and
/// definition.
#[derive(Default)]
struct Ledger {
    stats: WalkStats,
    logged: BTreeSet<(String, u32)>,
}

#[cfg(not(test))]
static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);
#[cfg(not(test))]
static FRAME: Mutex<Vec<Batch>> = Mutex::new(Vec::new());
#[cfg(not(test))]
static MODELS: Mutex<Vec<ModelParticle>> = Mutex::new(Vec::new());
#[cfg(not(test))]
static LEDGER: Mutex<Option<Ledger>> = Mutex::new(None);

#[cfg(not(test))]
fn with_ledger<R>(f: impl FnOnce(&mut Ledger) -> R) -> R {
    f(LEDGER.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Ledger::default))
}

/// Installs the host (boot).
#[cfg(not(test))]
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

#[cfg(not(test))]
fn host() -> Option<Arc<dyn Host>> {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(not(test))]
fn with_frame<R>(f: impl FnOnce(&mut Vec<Batch>) -> R) -> R {
    f(&mut FRAME.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The game view whose first-person weapon's effects are being drawn
/// (`one_frame::effects::draw`, the rows before the main view's), `NONE`
/// otherwise. The walks it answers are that weapon's: their batches carry
/// the view ([`Batch::first_person`]) so the renderer draws them with the
/// camera the view was sealed with.
static ORIGIN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(NONE);
const NONE: u32 = u32::MAX;

/// Walks answered from now on belong to the first-person weapon of game
/// view `view` (`Some`), or to the world (`None`).
pub fn set_origin(view: Option<u8>) {
    ORIGIN.store(view.map_or(NONE, u32::from), std::sync::atomic::Ordering::Relaxed);
}

/// The view [`set_origin`] named.
pub fn origin() -> Option<u8> {
    u8::try_from(ORIGIN.load(std::sync::atomic::Ordering::Relaxed)).ok()
}

/// `batches` marked as `view`'s first-person weapon's.
fn marked(mut batches: Vec<Batch>, view: Option<u8>) -> Vec<Batch> {
    batches.iter_mut().for_each(|b| b.first_person = view);
    batches
}

/// `layer_plan_15_particle_walk_<outcome>`.
#[cfg(not(test))]
fn count(outcome: &str, n: u64) {
    crate::native_layers::count(15, format_args!("particle_walk_{outcome}"), n);
}

// Tests run in parallel: each thread keeps its own host, frame and counts.
#[cfg(test)]
thread_local! {
    static HOST: std::cell::RefCell<Option<Arc<dyn Host>>> = const { std::cell::RefCell::new(None) };
    static FRAME: std::cell::RefCell<Vec<Batch>> = const { std::cell::RefCell::new(Vec::new()) };
    static TESTED: std::cell::RefCell<BTreeMap<String, u64>> = const { std::cell::RefCell::new(BTreeMap::new()) };
    static MODELS: std::cell::RefCell<Vec<ModelParticle>> = const { std::cell::RefCell::new(Vec::new()) };
    static LEDGER: std::cell::RefCell<Option<Ledger>> = const { std::cell::RefCell::new(None) };
}

#[cfg(not(test))]
fn with_models<R>(f: impl FnOnce(&mut Vec<ModelParticle>) -> R) -> R {
    f(&mut MODELS.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
fn with_models<R>(f: impl FnOnce(&mut Vec<ModelParticle>) -> R) -> R {
    MODELS.with(|b| f(&mut b.borrow_mut()))
}

#[cfg(test)]
fn with_ledger<R>(f: impl FnOnce(&mut Ledger) -> R) -> R {
    LEDGER.with(|l| f(l.borrow_mut().get_or_insert_with(Ledger::default)))
}

/// The walks since the start (`render.stats`' `effects.particles`).
pub fn stats() -> WalkStats {
    with_ledger(|l| l.stats.clone())
}

#[cfg(test)]
pub fn set_host(host: Arc<dyn Host>) {
    HOST.with(|h| *h.borrow_mut() = Some(host));
}

#[cfg(test)]
fn host() -> Option<Arc<dyn Host>> {
    HOST.with(|h| h.borrow().clone())
}

#[cfg(test)]
fn with_frame<R>(f: impl FnOnce(&mut Vec<Batch>) -> R) -> R {
    FRAME.with(|b| f(&mut b.borrow_mut()))
}

#[cfg(test)]
fn count(outcome: &str, n: u64) {
    TESTED.with(|t| *t.borrow_mut().entry(format!("particle_walk_{outcome}")).or_default() += n);
}

#[cfg(test)]
fn tested(outcome: &str) -> u64 {
    TESTED.with(|t| t.borrow().get(&format!("particle_walk_{outcome}")).copied().unwrap_or(0))
}

/// The walk entered with ESP `esp` (its return address) and EDI `edi`,
/// under `mxcsr` and `fcw`: it is always answered here (its batches taken
/// for the frame, its writes made) and the guest's walk never runs. A
/// refusal, or a callback other than `0x00224550` (`0x00224fd0` draws a
/// particle as a model part: no stage takes it), is a gap, logged once by
/// name, and the walk is answered with no particles; a walk that does not
/// read panics.
pub fn answer(mem: &mut dyn GuestMemory, esp: u32, edi: u32, mxcsr: u32, fcw: u16) {
    let Ok(call) = Call::at(&*mem, esp, edi) else {
        fault();
    };
    if call.callback == pw::MODEL_ENTRY {
        return answer_model(mem, call, mxcsr, fcw);
    }
    if call.callback != pe::ENTRY {
        count("other_callback", 1);
        return refused(&*mem, call.draw, &format!("callback_{:#x}", call.callback));
    }
    if let Some(name) = known_refusal(&*mem, call.draw) {
        return refused(&*mem, call.draw, name);
    }
    let taken = particle_births::births(&*mem, call, mxcsr, fcw).and_then(|b| {
        host().ok_or("no_host")?.accept(&*mem, &b.batches)?;
        Ok(b)
    });
    let Births { batches, writes } = match taken {
        Ok(b) => b,
        // The walk's or the batches' read faulted: a fault, not a gap.
        Err("fault") => fault(),
        Err(name) => return refused(&*mem, call.draw, name),
    };
    // The host has taken the batches: the walk is answered whatever the
    // writes do, so the guest never runs it over a part-written block.
    if write(mem, &writes).is_err() {
        count("write_fault", 1);
    }
    let particles = batches.iter().map(|b| b.spawns.len() as u64).sum();
    count("taken", 1);
    count("particles", particles);
    with_ledger(|l| {
        l.stats.taken += 1;
        l.stats.particles += particles;
    });
    with_frame(|f| f.extend(marked(batches, origin())));
}

/// The particle model's walk (callback `0x00224fd0`) answered by the
/// hook: its particles ([`model_particles`]) join the frame's for the
/// seal (`Host::publish_models`).
fn answer_model(mem: &mut dyn GuestMemory, call: Call, mxcsr: u32, fcw: u16) {
    let particles = model_particles(mem, call, mxcsr, fcw);
    with_models(|f| f.extend(particles));
}

/// The particle model's walk (callback `0x00224fd0`): its particles
/// ([`particle_births::model_births`]), the block's writes made in the
/// guest and the walk returning without running, as the particle walk
/// does. A refusal is a gap by name, and no particles; `fault` panics.
fn model_particles(mem: &mut dyn GuestMemory, call: Call, mxcsr: u32, fcw: u16) -> Vec<ModelParticle> {
    let ModelBirths { particles, writes } = match particle_births::model_births(&*mem, call, mxcsr, fcw) {
        Ok(b) => b,
        Err("fault") => fault(),
        Err(name) => {
            count("model_refused", 1);
            refused(&*mem, call.draw, name);
            return Vec::new();
        }
    };
    if write(mem, &writes).is_err() {
        count("write_fault", 1);
    }
    count("model_taken", 1);
    count("model_particles", particles.len() as u64);
    particles
}

/// Where the model walk's input block (`+0`, 0x54 bytes) and draw record
/// (`+0x60`: the model data, the tint register's index) sit in the scratch
/// the caller gives it.
pub const MODEL_SCRATCH: u32 = 0x100;

/// The walk of the `PRTM` draw `0x00224db0` for `system` at `location`,
/// the model data at `model`: the draw's prologue (its input block, the
/// emitter inputs the model reads cached) and the walk with callback
/// `0x00224fd0`, answered here as [`answer`] answers a hooked one, with no
/// guest code run (the draw's device setup has no native answer: the
/// particle model stage draws instead, `crate::native_particle_models`).
/// `scratch` is [`MODEL_SCRATCH`] bytes of the guest nothing else holds.
/// The walk's particles, in its order: a refusal is a gap by name, and
/// none; a walk that does not read panics.
pub fn walk_model(
    mem: &mut dyn GuestMemory, scratch: u32, system: u32, location: u32, model: u32, mxcsr: u32, fcw: u16,
) -> Vec<ModelParticle> {
    let (state, draw) = (scratch, scratch.wrapping_add(0x60));
    if mem.set_u32(draw, model).and_then(|()| mem.set_u32(draw.wrapping_add(4), u32::MAX)).is_err() {
        fault();
    }
    match engine::particle_model::start(&*mem, mxcsr, fcw, state, system, location, model) {
        Ok(block) => {
            if write(mem, &block).is_err() {
                fault();
            }
        }
        Err("fault") => fault(),
        Err(name) => {
            count("model_refused", 1);
            refused(&*mem, draw, name);
            return Vec::new();
        }
    }
    model_particles(mem, Call { system, location, callback: pw::MODEL_ENTRY, draw, state }, mxcsr, fcw)
}

/// A walk that does not read: a guest memory fault stops
/// (docs/graphics/retire-d3d.md).
fn fault() -> ! {
    panic!("particle walk 0x00175610 refused: fault (no guest walk or draw is left; fix the refusal)");
}

/// A walk nothing can draw: a gap, logged once by name and by the `prt3`
/// at `[draw]` (its path from the host, where it knows it), and counted by
/// name. The guest's walk is not run in its place, and its particles draw
/// as nothing.
fn refused(mem: &dyn GuestMemory, draw: u32, name: &str) {
    count("refused", 1);
    let definition = mem.u32(draw).unwrap_or(u32::MAX);
    let first = with_ledger(|l| {
        *l.stats.refused.entry(name.to_owned()).or_default() += 1;
        l.logged.insert((name.to_owned(), definition))
    });
    if !first {
        return;
    }
    match host().and_then(|h| h.tag_name(mem, definition)) {
        Some(tag) => crate::gap::once(format_args!("particle walk 0x00175610 refused: {name} (prt3 {tag})")),
        None => crate::gap::once(format_args!("particle walk 0x00175610 refused: {name}")),
    };
}

/// Why the draw `draw`'s system cannot be taken, known before the walk:
/// its definition's flags and class fail the mirror's check
/// (`particle_mirror::check`), or the host kept a refusal for it. `None`
/// when neither, or when the draw does not read (the walk names that).
pub fn known_refusal(m: &dyn GuestMemory, draw: u32) -> Option<&'static str> {
    let r = |at: u32| m.u32(at).ok();
    let (definition, bitmap) = (r(draw)?, r(draw.wrapping_add(4))?);
    let class = r(definition.wrapping_add(4))? as u16;
    if let Err(e) = nm::check(class) {
        return Some(e.name());
    }
    host()?.refused(definition, bitmap)
}

/// The block's bytes, in runs.
fn write(mem: &mut dyn GuestMemory, writes: &BTreeMap<u32, u8>) -> Result<(), guest_layout::memory::MemFault> {
    let mut run: Option<(u32, Vec<u8>)> = None;
    for (&at, &byte) in writes {
        match &mut run {
            Some((start, bytes)) if start.wrapping_add(bytes.len() as u32) == at => bytes.push(byte),
            _ => {
                if let Some((start, bytes)) = run.take() {
                    mem.write(start, &bytes)?;
                }
                run = Some((at, vec![byte]));
            }
        }
    }
    if let Some((start, bytes)) = run {
        mem.write(start, &bytes)?;
    }
    Ok(())
}

/// Batches the particle mirror drew (`effects_shadow::mirror`), for the
/// frame's set: they publish with the walk's at the scene's seal, in the
/// guest's order.
pub fn take(batches: Vec<Batch>) {
    count("mirrored", batches.iter().map(|b| b.spawns.len() as u64).sum());
    with_frame(|f| f.extend(marked(batches, origin())));
}

/// Takes the sprite batches for the scene being sealed. Model instances
/// still go to their own host.
pub fn frame_end() -> Vec<Batch> {
    let batches = with_frame(std::mem::take);
    let models = with_models(std::mem::take);
    if let Some(h) = host() {
        // Every frame: a frame with none replaces the last one's.
        h.publish_models(models);
    }
    batches
}

/// A new scene with the last frame's batches never sealed (a frame with
/// no game view, a map change): they are dropped, counted `unpublished`.
pub fn frame_begin() {
    let left = with_frame(std::mem::take);
    count("unpublished", left.len() as u64);
    count("model_unpublished", with_models(std::mem::take).len() as u64);
}

/// The walk's hook, inside `native_particles`' build (on with the native
/// renderer, `impl.render.native`).
pub(crate) fn build(b: &mut Builder) {
    // The guest's walk never runs: every call is answered above.
    b.raw()
        .implement(&WALK, "native_particle_walk", |cpu, ctx, _| {
            let rt = Arc::clone(ctx.runtime());
            answer(&mut *rt.memory(), cpu.esp, cpu.edi, cpu.mxcsr, cpu.x87.control);
            ctx.memory().ret(cpu, POP)
        })
        .context_only()
        .optional()
        .replaces_guest();
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::function_eval::constant::ONE;
    use guest_layout::memory::FlatMemory;
    use std::sync::Mutex;

    const ESP: u32 = 0x0050_0000;
    const STATE: u32 = 0x0050_1000;
    const SYSTEM: u32 = 0x0050_2000;
    const LOCATION: u32 = 0x0050_3000;
    const DRAW: u32 = 0x0050_4000;
    const TAG_TABLE: u32 = 0x0050_5000;
    const DEF: u32 = 0x0050_6000;
    const BITMAP: u32 = 0x0050_7000;

    /// A call of the walk with `callback`; `tags` false leaves the tag
    /// table unset, so the definition's read faults.
    fn world(callback: u32, tags: bool) -> FlatMemory {
        let mut m = FlatMemory::new(0x0045_0000, 0x0010_0000);
        m.set_u32(ONE, 1.0f32.to_bits()).unwrap();
        for (i, v) in [SYSTEM, LOCATION, callback, DRAW].into_iter().enumerate() {
            m.set_u32(ESP + 4 + 4 * i as u32, v).unwrap();
        }
        if tags {
            // Tag 0 of no group the resolver reads: definition 0.
            m.set_u32(pw::TAGS, TAG_TABLE).unwrap();
        }
        // No emitter.
        m.set_u32(LOCATION + 4, u32::MAX).unwrap();
        m
    }

    #[derive(Default)]
    struct Recorder {
        refuse: Option<&'static str>,
        /// What `refused` answers for `(DEF, BITMAP)`.
        kept: Option<&'static str>,
        accepted: Mutex<usize>,
    }

    impl Host for Recorder {
        fn accept(&self, _: &dyn GuestMemory, _: &[Batch]) -> Result<(), &'static str> {
            *self.accepted.lock().unwrap() += 1;
            self.refuse.map_or(Ok(()), Err)
        }
        fn refused(&self, definition: u32, bitmap: u32) -> Option<&'static str> {
            self.kept.filter(|_| (definition, bitmap) == (DEF, BITMAP))
        }
    }

    #[test]
    #[should_panic(expected = "refused: fault")]
    fn an_unreadable_walk_panics_by_name() {
        let mut m = world(pe::ENTRY, false);
        set_host(Arc::new(Recorder::default()));
        answer(&mut m, ESP, STATE, 0x1f80, 0x027f);
    }

    #[test]
    fn the_hosts_refusal_is_a_gap_by_its_name() {
        let mut m = world(pe::ENTRY, true);
        set_host(Arc::new(Recorder { refuse: Some("template"), ..Default::default() }));
        answer(&mut m, ESP, STATE, 0x1f80, 0x027f);
        assert!(!crate::gap::once("particle walk 0x00175610 refused: template"), "logged");
        assert_eq!(tested("taken"), 0);
    }

    #[test]
    fn another_callback_is_a_gap_by_its_address_and_never_the_guests() {
        // The prt3 draw's own entry is no callback.
        let mut m = world(0x0022_43c0, true);
        set_host(Arc::new(Recorder::default()));
        answer(&mut m, ESP, STATE, 0x1f80, 0x027f);
        assert!(!crate::gap::once("particle walk 0x00175610 refused: callback_0x2243c0"), "logged");
        assert_eq!(tested("other_callback"), 1);
        assert_eq!(tested("refused"), 1);
        assert_eq!(tested("taken"), 0);
    }

    /// A walk whose tag table faults, so the model's walk would refuse
    /// `fault`, drawn through a readable definition of `class`.
    fn drawn(class: u16) -> FlatMemory {
        let mut m = world(pe::ENTRY, false);
        m.set_u32(DRAW, DEF).unwrap();
        m.set_u32(DRAW + 4, BITMAP).unwrap();
        m.set_u16(DEF + 4, class).unwrap();
        m
    }

    #[test]
    fn a_definition_known_refused_is_a_gap_at_the_entry_by_the_kept_name() {
        set_host(Arc::new(Recorder { kept: Some("input_the_gpu_lacks_16"), ..Default::default() }));
        let mut m = drawn(0);
        answer(&mut m, ESP, STATE, 0x1f80, 0x027f);
        assert!(!crate::gap::once("particle walk 0x00175610 refused: input_the_gpu_lacks_16"), "logged");
    }

    #[test]
    fn the_mirrors_check_needs_no_host() {
        set_host(Arc::new(Recorder::default()));
        let mut m = drawn(3);
        answer(&mut m, ESP, STATE, 0x1f80, 0x027f);
        assert!(!crate::gap::once("particle walk 0x00175610 refused: orientation_3"), "logged");
    }

    /// A host that knows one tag's path.
    struct Named;

    impl Host for Named {
        fn accept(&self, _: &dyn GuestMemory, _: &[Batch]) -> Result<(), &'static str> {
            Ok(())
        }
        fn refused(&self, _: u32, _: u32) -> Option<&'static str> {
            None
        }
        fn tag_name(&self, _: &dyn GuestMemory, definition: u32) -> Option<String> {
            (definition == DEF).then(|| "effects\\cinematics\\03\\slipspace_core".to_owned())
        }
    }

    #[test]
    fn a_refusal_names_its_tag_once_and_counts_by_name_every_walk() {
        set_host(Arc::new(Named));
        let mut m = drawn(3);
        for _ in 0..3 {
            answer(&mut m, ESP, STATE, 0x1f80, 0x027f);
        }
        assert!(
            !crate::gap::once("particle walk 0x00175610 refused: orientation_3 (prt3 effects\\cinematics\\03\\slipspace_core)"),
            "logged with the tag's path"
        );
        let s = stats();
        assert_eq!(s.refused.get("orientation_3"), Some(&3), "each walk counts");
        assert_eq!((s.taken, s.particles), (0, 0));
        assert_eq!(tested("refused"), 3);
    }

    #[test]
    fn a_taken_walk_counts_in_the_stats() {
        set_host(Arc::new(Recorder::default()));
        let mut m = world(pe::ENTRY, true);
        answer(&mut m, ESP, STATE, 0x1f80, 0x027f);
        let s = stats();
        assert_eq!((s.taken, s.particles), (1, 0));
        assert!(s.refused.is_empty());
    }

    fn a_model_particle() -> ModelParticle {
        ModelParticle {
            model: 1,
            shader: 2,
            slot: 0,
            part: [0, 0],
            emitted: engine::particle_walk::Emitted {
                    particle: 0,
                    position: [0; 3],
                    axis: [0; 3],
                    size: 0,
                    tint: [0; 4],
                    inputs: [0; 16],
                    cached: 0,
                    words: 0,
                    packed: 0,
                    lane: 0,
                },
            placement: engine::particle_model::Placement { rows: [[0.0; 4]; 3], tint: [0.0; 4] },
        }
    }

    #[test]
    fn a_model_draws_walk_is_made_here_over_the_prologues_block() {
        const SCRATCH: u32 = 0x0050_9000;
        const MODEL: u32 = 0x0050_8000;
        let mut m = world(pw::MODEL_ENTRY, true);
        set_host(Arc::new(Recorder::default()));
        // No particle input to cache; the draw record names the model.
        let particles = walk_model(&mut m, SCRATCH, SYSTEM, LOCATION, MODEL, 0x1f80, 0x027f);
        // Returned to the caller's stage, not kept for the seal.
        assert!(particles.is_empty());
        assert!(with_models(|f| f.is_empty()));
        assert_eq!((m.u32(SCRATCH + 0x44).unwrap(), m.u32(SCRATCH + 0x48).unwrap()), (0, SYSTEM));
        assert_eq!((m.u32(SCRATCH + 0x4c).unwrap(), m.u32(SCRATCH + 0x50).unwrap()), (LOCATION, 0));
        assert_eq!((m.u32(SCRATCH + 0x60).unwrap(), m.u32(SCRATCH + 0x64).unwrap()), (MODEL, u32::MAX));
        assert_eq!((tested("model_taken"), tested("model_refused")), (1, 0));
    }

    #[test]
    fn a_model_walk_is_answered_counted_and_sealed_to_the_hosts_model_stage() {
        #[derive(Default)]
        struct Models(Mutex<Vec<usize>>);
        impl Host for Models {
            fn accept(&self, _: &dyn GuestMemory, _: &[Batch]) -> Result<(), &'static str> {
                Ok(())
            }
            fn refused(&self, _: u32, _: u32) -> Option<&'static str> {
                None
            }
            fn publish_models(&self, p: Vec<ModelParticle>) {
                self.0.lock().unwrap().push(p.len());
            }
        }
        let host = Arc::new(Models::default());
        set_host(host.clone());
        let mut m = world(pw::MODEL_ENTRY, true);
        answer(&mut m, ESP, STATE, 0x1f80, 0x027f);
        // The walk was answered: the block took its records, no refusal.
        assert_eq!(m.u32(STATE + 0x48).unwrap(), SYSTEM);
        assert_eq!((tested("model_taken"), tested("model_particles"), tested("other_callback")), (1, 0, 0));
        assert_eq!(tested("refused"), 0);
        // With a particle in the frame the seal hands it to the model stage.
        with_models(|f| f.push(a_model_particle()));
        assert!(frame_end().is_empty());
        assert_eq!(host.0.lock().unwrap().as_slice(), &[1]);
        assert!(with_models(|f| f.is_empty()));
    }

    #[test]
    fn a_model_frame_never_sealed_is_dropped_and_counted() {
        set_host(Arc::new(Recorder::default()));
        with_models(|f| f.push(a_model_particle()));
        frame_begin();
        assert_eq!(tested("model_unpublished"), 1);
    }

    #[test]
    fn no_host_is_a_gap() {
        let mut m = world(pe::ENTRY, true);
        HOST.with(|h| *h.borrow_mut() = None);
        answer(&mut m, ESP, STATE, 0x1f80, 0x027f);
        assert!(!crate::gap::once("particle walk 0x00175610 refused: no_host"), "logged");
    }

    #[test]
    fn a_taken_walk_writes_the_block_and_the_seal_takes_its_frame() {
        set_host(Arc::new(Recorder::default()));
        let mut m = world(pe::ENTRY, true);
        answer(&mut m, ESP, STATE, 0x1f80, 0x027f);
        // A new system and location take the block's records.
        assert_eq!(m.u32(STATE + 0x48).unwrap(), SYSTEM);
        assert_eq!(m.u32(STATE + 0x4c).unwrap(), LOCATION);
        assert_eq!((tested("taken"), tested("particles")), (1, 0));
        with_frame(|f| f.push(Batch {
            key: native_render::particle_mirror::Key { definition: 1, bitmap: 2, tint: [0; 4], size: 0 },
            spawns: vec![],
            first_person: None,
            origin: None,
        }));
        let batches = frame_end();
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].key.bitmap, 2);
        frame_begin();
        assert_eq!(tested("unpublished"), 0);
    }

    #[test]
    fn a_frame_never_sealed_is_dropped_and_counted() {
        set_host(Arc::new(Recorder::default()));
        with_frame(|f| {
            f.push(Batch {
                key: native_render::particle_mirror::Key { definition: 1, bitmap: 2, tint: [0; 4], size: 0 },
                spawns: vec![],
                first_person: None,
                origin: None,
            })
        });
        frame_begin();
        assert_eq!(tested("unpublished"), 1);
        assert!(with_frame(|f| f.is_empty()));
    }

    #[test]
    fn writes_go_in_runs() {
        let mut m = FlatMemory::new(0x1000, 0x100);
        let w: BTreeMap<u32, u8> = [(0x1000, 1), (0x1001, 2), (0x1010, 3)].into_iter().collect();
        write(&mut m, &w).unwrap();
        assert_eq!(m.bytes(0x1000, 2).unwrap(), [1, 2]);
        assert_eq!(m.u8(0x1010).unwrap(), 3);
        let far: BTreeMap<u32, u8> = [(0x9000, 1)].into_iter().collect();
        assert!(write(&mut m, &far).is_err());
    }
}
