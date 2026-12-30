//! What a run of the simulation has in the level at a moment
//! (docs/apps/studio/level-view.md, "A run of the simulation"): characters,
//! vehicles, weapons and the rest at the nodes the run has them at. The run
//! is another process, or a film of one, and the client says how it stands.
//!
//! ```text
//!  level.bodies ─> Moment ─> Motion: from what is on show to the new one ─┐
//!  their tags ─> a thread: the map again, one model after another ─> Known ┴─> SceneLayer
//! ```
//!
//! A body whose model is still being read, or has none, or another number of
//! nodes than the run says, is not drawn and is named in `level.status`.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use frame_scene::NodeMatrix;
use frame_types::{RenderCamera, Slot};
use level_frame::SceneLayer;
use level_objects::host::{HostObjects, HostPlacement};
use map::TagId;
use native_render::{FrameOp, Stage};
use scenario_edit::native_view::invert;

use crate::read;
use crate::scene::{self, Lit, Staged};
use crate::state::Shared;
use crate::wire::{Body, OpenParams};

/// Their keys in the frame's scene begin here, clear of the placed objects'.
const KEYS: u32 = 0x4000_0000;
/// A step this long between two moments is a jump, a death or a new life:
/// the body is at its new place at once. World units.
const JUMP: f32 = 4.0;

/// One moment of a run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moment {
    pub bodies: Vec<Body>,
    /// How long they take to get there from where the last one had them.
    pub over: Duration,
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let long = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    (long > 1e-4).then(|| v.map(|x| x / long))
}

fn part_way(a: &[f32; 13], b: &[f32; 13], part: f32) -> [f32; 13] {
    let mut out: [f32; 13] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part);
    let axis = |m: &[f32; 13], at: usize| [m[at], m[at + 1], m[at + 2]];
    // Part of a turn is a turn: straight lines between the ends of two axes
    // would shrink the body on the way.
    let (forward, up) = (unit(axis(&out, 1)), axis(&out, 7));
    let Some(f) = forward else { return *b };
    let along = (0..3).map(|i| up[i] * f[i]).sum::<f32>();
    let Some(u) = unit(std::array::from_fn(|i| up[i] - f[i] * along)) else { return *b };
    let left = [u[1] * f[2] - u[2] * f[1], u[2] * f[0] - u[0] * f[2], u[0] * f[1] - u[1] * f[0]];
    out[1..4].copy_from_slice(&f);
    out[4..7].copy_from_slice(&left);
    out[7..10].copy_from_slice(&u);
    out
}

impl Body {
    pub fn place(&self) -> [f32; 3] {
        [self.at[10], self.at[11], self.at[12]]
    }

    /// `part` of the way from here to `to`, 0 to 1. All the way at once when
    /// it is another thing by now or went too far to have moved there.
    pub fn toward(&self, to: &Body, part: f32) -> Body {
        let (a, b) = (self.place(), to.place());
        let far = (0..3).map(|i| (b[i] - a[i]).powi(2)).sum::<f32>() > JUMP * JUMP;
        if part >= 1.0 || far || self.object != to.object || self.nodes.len() != to.nodes.len() {
            return to.clone();
        }
        let part = part.max(0.0);
        Body {
            at: part_way(&self.at, &to.at, part),
            nodes: self.nodes.iter().zip(&to.nodes).map(|(a, b)| part_way(a, b, part)).collect(),
            ..to.clone()
        }
    }
}

/// From one moment to the next.
#[derive(Default)]
struct Motion {
    from: HashMap<u32, Body>,
    to: Option<Arc<Moment>>,
    since: Option<Instant>,
}

impl Motion {
    fn part(&self, now: Instant) -> f32 {
        let (Some(to), Some(since)) = (&self.to, self.since) else { return 1.0 };
        if to.over.is_zero() {
            return 1.0;
        }
        (now.saturating_duration_since(since).as_secs_f32() / to.over.as_secs_f32()).min(1.0)
    }

    /// Everything as it stands at `now`.
    fn at(&self, now: Instant) -> Vec<Body> {
        let part = self.part(now);
        let bodies = self.to.iter().flat_map(|m| &m.bodies);
        bodies.map(|b| self.from.get(&b.id).map_or_else(|| b.clone(), |from| from.toward(b, part))).collect()
    }

    /// `to` is where it goes from now on.
    fn go(&mut self, to: Option<&Arc<Moment>>, now: Instant) {
        let same = match (&self.to, to) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.from = self.at(now).into_iter().map(|b| (b.id, b)).collect();
        (self.to, self.since) = (to.cloned(), Some(now));
    }
}

/// What the reader found of one tag.
enum Found {
    /// Its model is among these.
    Model(TagId, Box<HostObjects>),
    /// It has none, as in the game.
    Nothing(TagId),
    Not(TagId, String),
    /// The map did not open again.
    Failed(String),
}

/// The map read once more on a thread of its own, one model after another as
/// a run needs them. It ends when its other end goes.
struct Reader {
    wants: mpsc::Sender<TagId>,
    found: mpsc::Receiver<Found>,
}

impl Reader {
    fn start(ctx: gfx::GfxContext, shared: Arc<Shared>, open: OpenParams) -> Self {
        let (wants, wanted) = mpsc::channel();
        let (send, found) = mpsc::channel();
        let failed = send.clone();
        let work = move || {
            background::load_current();
            let say = |one: Found| {
                let heard = send.send(one).is_ok();
                shared.poke();
                heard
            };
            if let Err(why) = read_on(&ctx, &open, &wanted, &say) {
                eprintln!("level-view: {}: the models of a run: {why}", open.name);
                say(Found::Failed(why));
            }
        };
        if let Err(e) = std::thread::Builder::new().name("level-view bodies".into()).spawn(work) {
            let _ = failed.send(Found::Failed(format!("starting the reader: {e}")));
        }
        Self { wants, found }
    }
}

fn read_on(ctx: &gfx::GfxContext, open: &OpenParams, wanted: &mpsc::Receiver<TagId>, say: &dyn Fn(Found) -> bool) -> Result<(), String> {
    let source = read::source(open)?;
    let (_, tables, _) = read::tables(open);
    let mut loader = tables.loader(scene::files(&source)?)?;
    for tag in wanted {
        let gpu = (&ctx.device, &ctx.queue);
        let added = if loader.is_bare(tag) {
            loader.add_bare(tag, gpu).map(|()| true)
        } else {
            let read = loader.read(tag);
            loader.release();
            loader.add(read, gpu)
        };
        let one = match added {
            Ok(true) => {
                let objects = loader.objects();
                let there = HostPlacement {
                    key: KEYS,
                    definition: tag,
                    placement: NodeMatrix::IDENTITY,
                    light: None,
                    nodes: None,
                    colours: None,
                };
                // Built here, so that no frame of the level waits for them.
                // What does not build is said by the frame that wants it.
                let _ = objects.build_pipelines(&there, tables.defaults, Some(0.0), scene::target(&ctx.device));
                Found::Model(tag, Box::new(objects))
            }
            Ok(false) => Found::Nothing(tag),
            Err(why) => Found::Not(tag, why),
        };
        if !say(one) {
            break;
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
enum Known {
    Reading,
    Model,
    Nothing,
    Not(String),
}

/// The bodies as a layer of the frame's scene.
pub struct Bodies {
    ctx: gfx::GfxContext,
    shared: Arc<Shared>,
    reader: Option<Reader>,
    /// Why the map did not open again.
    failed: Option<String>,
    known: HashMap<TagId, Known>,
    objects: Option<HostObjects>,
    motion: Motion,
    placements: Vec<HostPlacement>,
    /// The ids of the bodies that are not drawn.
    missing: Vec<u32>,
    defaults: Option<frame_scene::Defaults>,
    started: Instant,
    last: Staged,
}

impl Bodies {
    pub fn new(ctx: gfx::GfxContext, shared: Arc<Shared>) -> Self {
        Self {
            ctx,
            shared,
            reader: None,
            failed: None,
            known: HashMap::new(),
            objects: None,
            motion: Motion::default(),
            placements: Vec::new(),
            missing: Vec::new(),
            defaults: None,
            started: Instant::now(),
            last: Staged::default(),
        }
    }

    /// The models are the level's that is gone.
    pub fn another_level(&mut self) {
        *self = Self::new(self.ctx.clone(), Arc::clone(&self.shared));
    }

    pub fn any(&self) -> bool {
        !self.placements.is_empty()
    }

    pub fn count(&self) -> usize {
        self.placements.len()
    }

    pub fn missing(&self) -> &[u32] {
        &self.missing
    }

    /// Whether they are between two moments of the run at `now`.
    pub fn moves(&self, now: Instant) -> bool {
        self.any() && self.motion.part(now) < 1.0
    }

    pub fn is_compiling(&self) -> bool {
        self.any() && self.last.compiling
    }

    /// What of them is not drawn, each named.
    pub fn gaps(&self) -> Vec<String> {
        if self.motion.to.is_none() {
            return Vec::new();
        }
        let not = self.known.iter().filter_map(|(tag, known)| match known {
            Known::Not(why) => Some(format!("object {:#010x}: {why}", tag.0)),
            _ => None,
        });
        let mut gaps: Vec<String> = not.collect();
        gaps.sort_unstable();
        gaps.extend(self.failed.iter().chain(&self.last.error).cloned());
        let mut gaps: Vec<String> = gaps.into_iter().map(|gap| format!("the run: {gap}")).collect();
        gaps.extend(scene::by_reason(&self.last.left_out));
        gaps
    }

    /// Takes in what the reader has done.
    fn take_models(&mut self) {
        while let Some(found) = self.reader.as_ref().and_then(|r| r.found.try_recv().ok()) {
            match found {
                Found::Model(tag, objects) => {
                    self.objects = Some(*objects);
                    self.known.insert(tag, Known::Model);
                }
                Found::Nothing(tag) => {
                    self.known.insert(tag, Known::Nothing);
                }
                Found::Not(tag, why) => {
                    self.known.insert(tag, Known::Not(why));
                }
                Found::Failed(why) => self.failed = Some(why),
            }
        }
    }

    /// Reads the models of `tags` that nobody has asked for.
    fn want(&mut self, open: &OpenParams, tags: BTreeSet<u32>) {
        for tag in tags.into_iter().map(TagId).filter(|tag| *tag != TagId::NULL) {
            if self.failed.is_some() || self.known.contains_key(&tag) {
                continue;
            }
            let reader = self.reader.get_or_insert_with(|| Reader::start(self.ctx.clone(), Arc::clone(&self.shared), open.clone()));
            if reader.wants.send(tag).is_ok() {
                self.known.insert(tag, Known::Reading);
            }
        }
    }

    /// Puts everything where `moment` has it at `now`, lit as `lit` lights
    /// what stands there.
    pub fn follow(&mut self, open: Option<&OpenParams>, moment: Option<&Arc<Moment>>, lit: Option<&Lit>, now: Instant) {
        self.motion.go(moment, now);
        self.take_models();
        if let (Some(open), Some(moment)) = (open, moment) {
            self.want(open, moment.bodies.iter().map(|b| b.object).collect());
        }
        self.placements.clear();
        self.missing.clear();
        let bodies = self.motion.at(now);
        if let (Some(objects), Some(lit)) = (&mut self.objects, lit) {
            lit.lend_ground(objects);
            self.defaults = lit.defaults();
        }
        for (n, body) in bodies.into_iter().enumerate() {
            let tag = TagId(body.object);
            if self.known.get(&tag) == Some(&Known::Nothing) {
                continue;
            }
            let ready = self.known.get(&tag) == Some(&Known::Model);
            let at = NodeMatrix::from_words(&body.at);
            let placed = match (&self.objects, lit) {
                (Some(objects), Some(lit)) if ready => placed(objects, lit, KEYS + n as u32, &body, at),
                _ => None,
            };
            match placed {
                Some(placed) => self.placements.push(placed),
                None => self.missing.push(body.id),
            }
        }
    }
}

/// `body` for the frame; `None` when its nodes are not its model's.
fn placed(objects: &HostObjects, lit: &Lit, key: u32, body: &Body, at: NodeMatrix) -> Option<HostPlacement> {
    let definition = TagId(body.object);
    let count = objects.nodes_of(definition)?;
    let nodes = if body.nodes.is_empty() {
        None
    } else if body.nodes.len() == count {
        let back = invert(&at);
        Some(body.nodes.iter().map(|n| back.compose(&NodeMatrix::from_words(n))).collect())
    } else {
        return None;
    };
    Some(HostPlacement {
        key,
        definition,
        placement: at,
        light: lit.light_of(objects, definition, &at),
        nodes,
        colours: body.colours.or_else(|| objects.change_colours(definition)),
    })
}

impl SceneLayer for Bodies {
    fn name(&self) -> &'static str {
        "a run's bodies"
    }

    fn build(&mut self, scene: &mut frame_scene::SceneBuilder, camera: &RenderCamera) -> Vec<(Slot, Box<dyn Stage>)> {
        scene::stages(self.build_ops(scene, camera))
    }

    fn build_ops(&mut self, scene: &mut frame_scene::SceneBuilder, _: &RenderCamera) -> Vec<(Slot, FrameOp)> {
        let Some(objects) = &self.objects else { return Vec::new() };
        let time = self.started.elapsed().as_secs_f64();
        self.last.draw(scene, (objects, self.placements.as_slice()), self.defaults, time, &self.ctx.device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(x: f32, forward: [f32; 3], left: [f32; 3]) -> [f32; 13] {
        let [f, l] = [forward, left];
        [1.0, f[0], f[1], f[2], l[0], l[1], l[2], 0.0, 0.0, 1.0, x, 0.0, 0.0]
    }

    fn body(x: f32) -> Body {
        let at = node(x, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        Body { id: 7, object: 3, at, nodes: vec![at], colours: None }
    }

    #[test]
    fn a_body_goes_from_one_moment_to_the_next_in_its_time() {
        let t0 = Instant::now();
        let moment = |x: f32, over| Arc::new(Moment { bodies: vec![body(x)], over: Duration::from_millis(over) });
        let mut m = Motion::default();
        m.go(Some(&moment(0.0, 100)), t0);
        assert_eq!(m.at(t0)[0].place()[0], 0.0, "the first has nothing to come from");
        let next = moment(1.0, 100);
        m.go(Some(&next), t0);
        assert!((m.at(t0 + Duration::from_millis(50))[0].place()[0] - 0.5).abs() < 1e-4);
        assert!((m.at(t0 + Duration::from_millis(50))[0].nodes[0][10] - 0.5).abs() < 1e-4);
        // The same one again does not begin anew, and another goes on from
        // where it is on show.
        m.go(Some(&next), t0 + Duration::from_millis(50));
        m.go(Some(&moment(2.5, 100)), t0 + Duration::from_millis(50));
        assert!((m.at(t0 + Duration::from_millis(100))[0].place()[0] - 1.5).abs() < 1e-4);
        assert_eq!(m.at(t0 + Duration::from_secs(9))[0].place()[0], 2.5);
        m.go(None, t0 + Duration::from_secs(9));
        assert!(m.at(t0 + Duration::from_secs(9)).is_empty());
    }

    #[test]
    fn a_new_life_and_another_model_are_there_at_once() {
        assert_eq!(body(0.0).toward(&body(30.0), 0.1).place()[0], 30.0);
        let other = Body { object: 4, ..body(1.0) };
        assert_eq!(body(0.0).toward(&other, 0.1), other);
        let limbs = Body { nodes: vec![body(1.0).at; 2], ..body(1.0) };
        assert_eq!(body(0.0).toward(&limbs, 0.1), limbs);
    }

    #[test]
    fn half_a_turn_keeps_a_bodys_size_and_its_axes_square() {
        let a = Body { at: node(0.0, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), nodes: Vec::new(), ..body(0.0) };
        let b = Body { at: node(0.0, [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]), nodes: Vec::new(), ..body(0.0) };
        let half = a.toward(&b, 0.5).at;
        let s = std::f32::consts::FRAC_1_SQRT_2;
        for (got, want) in half[1..10].iter().zip([s, s, 0.0, -s, s, 0.0, 0.0, 0.0, 1.0]) {
            assert!((got - want).abs() < 1e-4, "{half:?}");
        }
    }
}
