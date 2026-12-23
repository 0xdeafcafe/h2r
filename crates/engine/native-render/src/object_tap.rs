//! A tap on the objects stage's encode for one armed object
//! (`render.object`'s `gpu` stage, docs/extensions/agent/agent-api-render-checks.md,
//! "render.object"). Nothing is recorded until [`arm`] names a handle; the
//! encode ([`crate::object_program_gpu::LitObjects::draws_with_view`]) then
//! notes, for each planned draw of that object, the packet it made or why it
//! made none. A pass that fails notes the reason against every armed draw it
//! held. The records include every run of a pass in the same scene frame.

use std::cell::Cell;
use std::sync::Mutex;

/// One planned draw of the armed object and what the encode did with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawTap {
    /// The pass that encoded it: `objects:view0:opaque`, `objects:view0:late`
    /// (each with `:mirror` on replay), or e.g. `objects:view0:layer15`.
    pub pass: String,
    /// The pass's target size in texels.
    pub target: (u32, u32),
    /// The part's index in the model's lit set; for a `planned` record,
    /// its index in its section (as `key`'s).
    pub part: usize,
    /// The part's model section and index in it, as the scene names it:
    /// how a `planned` record finds the draws its part made.
    pub key: Option<(u16, u8)>,
    pub implementation: usize,
    /// The program and buffer indices in the model's lit set.
    pub program: usize,
    pub buffer: usize,
    /// `encoded`, or `dropped` with `reason`.
    pub outcome: String,
    pub reason: Option<String>,
    /// Packets the draw made: one per index range.
    pub packets: usize,
    /// Per packet: `(first_index, index_count)`.
    pub ranges: Vec<(u32, u32)>,
    /// The vertex offset: indexed packets read the buffer from vertex 0.
    pub base_vertex: i32,
    /// The part's whole index range: `(first, count)`.
    pub part_indices: (u32, u32),
    /// The part's rows in the scene's node palette: `(first, count)`.
    pub palette: (u32, u32),
    pub cull: String,
    pub front_face: String,
    pub depth_write: bool,
    pub depth_compare: String,
    pub blend: String,
    pub alpha_test: bool,
    /// Packed ARGB values of c0 and c1 for the eight combiner stages
    /// and final combiner. A plan with no draw has no pixel uniforms.
    pub pixel_argb: Option<[[u32; 9]; 2]>,
    pub fitted_light: Option<bool>,
    pub ambient_fill: Option<bool>,
    pub color_writes: u32,
    pub stencil: bool,
    pub stipple: bool,
}

#[cfg(feature = "gpu")]
impl DrawTap {
    pub(crate) fn set_pixel(&mut self, pixel: &shaders::psh::PixelUniforms, missing_weight: bool) {
        let fitted = pixel.eye[3].is_sign_negative();
        self.fitted_light = Some(fitted);
        self.ambient_fill = Some(fitted && missing_weight);
        self.pixel_argb = Some([pixel.c0.map(crate::light_look::repack), pixel.c1.map(crate::light_look::repack)]);
    }
}

struct Tap {
    armed: Option<u32>,
    frame: u64,
    draws: Vec<DrawTap>,
}

static TAP: Mutex<Tap> = Mutex::new(Tap { armed: None, frame: 0, draws: Vec::new() });

/// Store the label's parts so unarmed layer runs allocate no strings.
#[derive(Clone, Copy)]
pub enum Pass {
    Objects { view: u32, slot: &'static str, mirror: bool },
    Layer { view: u32, layer: u8 },
}

thread_local! {
    static PASS: Cell<Option<Pass>> = const { Cell::new(None) };
}

fn tap() -> std::sync::MutexGuard<'static, Tap> {
    TAP.lock().unwrap_or_else(|e| e.into_inner())
}

/// Records the encodes that follow for `handle`. Arming another handle drops
/// what the last one recorded.
pub fn arm(handle: u32) {
    let mut t = tap();
    if t.armed != Some(handle) {
        t.armed = Some(handle);
        t.draws.clear();
    }
}

/// Stops recording and drops the records.
pub fn disarm() {
    let mut t = tap();
    t.armed = None;
    t.draws.clear();
}

/// The armed handle, if any.
pub fn armed() -> Option<u32> {
    tap().armed
}

/// Restore the enclosing encode on this thread, including on errors.
#[must_use]
pub struct PassScope(Option<Pass>, std::marker::PhantomData<*const ()>);

impl Drop for PassScope {
    fn drop(&mut self) {
        PASS.set(self.0);
    }
}

pub fn pass_scope(pass: Pass) -> PassScope {
    PassScope(PASS.replace(Some(pass)), std::marker::PhantomData)
}

/// The pass label set on this thread.
pub fn pass_label() -> String {
    match PASS.get() {
        Some(Pass::Objects { view, slot, mirror }) => format!("objects:view{view}:{slot}{}", if mirror { ":mirror" } else { "" }),
        Some(Pass::Layer { view, layer }) => format!("objects:view{view}:layer{layer}"),
        None => "objects".to_owned(),
    }
}

/// Starts the records of scene frame `frame`: those of another frame go.
/// Every pass of one frame (the plan, each encode in each view and slot)
/// adds to the same set.
pub fn begin_frame(frame: u64) {
    let mut t = tap();
    if t.frame != frame {
        t.frame = frame;
        t.draws.clear();
    }
}

/// Keeps a record, unless an equal one is kept (an encode that runs twice).
pub fn note(draw: DrawTap) {
    let mut t = tap();
    if !t.draws.contains(&draw) {
        t.draws.push(draw);
    }
}

/// How many records are kept: the start of what an encode is about to add.
pub fn len() -> usize {
    tap().draws.len()
}

/// Marks the records from `start` on as dropped for `reason`.
pub fn drop_from(start: usize, reason: &str) {
    for d in tap().draws.iter_mut().skip(start) {
        d.outcome = "dropped".to_owned();
        d.reason = Some(reason.to_owned());
        d.packets = 0;
    }
}

/// Marks the records from `start` on as encoded: one packet per range.
pub fn encoded_from(start: usize) {
    for d in tap().draws.iter_mut().skip(start) {
        d.outcome = "encoded".to_owned();
        d.reason = None;
        d.packets = d.ranges.len();
    }
}

/// A part the scene holds for the object (`section`, its `part` there),
/// before any encode.
pub fn note_planned(pass: &str, section: u16, part: u8, implementation: usize) {
    note(DrawTap {
        pass: pass.to_owned(),
        part: usize::from(part),
        key: Some((section, part)),
        implementation,
        outcome: "planned".to_owned(),
        reason: Some("no objects-pass packet was made for it this frame (a plan refusal, another layer's pass, or an encode not yet run)".to_owned()),
        ..Default::default()
    });
}

/// The records, in encode order.
pub fn snapshot() -> Vec<DrawTap> {
    tap().draws.clone()
}

/// A draw dropped before the encode (the plan refused it).
pub fn note_plan_refusal(pass: &str, reason: String) {
    note(DrawTap { pass: pass.to_owned(), outcome: "dropped".to_owned(), reason: Some(reason), ..Default::default() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_keeps_every_draw_of_every_pass_and_the_next_frame_replaces_them() {
        disarm();
        arm(7);
        begin_frame(1);
        let draw = |pass: &str, part: usize| DrawTap { pass: pass.into(), part, outcome: "dropped".into(), ranges: vec![(0, 3)], ..Default::default() };
        // Two encodes of one pass and slot, as two sorted runs make.
        note(draw("objects:view0:opaque", 1));
        note(draw("objects:view0:opaque", 2));
        note(draw("objects:view0:late", 3));
        note(draw("objects:view0:opaque", 2));
        assert_eq!(snapshot().len(), 3, "all parts listed, an equal record once");
        drop_from(0, "pending");
        encoded_from(2);
        let s = snapshot();
        assert_eq!((s[0].outcome.as_str(), s[0].reason.as_deref()), ("dropped", Some("pending")));
        assert_eq!((s[2].outcome.as_str(), s[2].packets), ("encoded", 1));
        note_planned("objects:view0:planned", 1, 9, 0);
        assert_eq!(snapshot().last().unwrap().outcome, "planned");
        begin_frame(1);
        assert_eq!(snapshot().len(), 4, "the same frame adds");
        begin_frame(2);
        assert!(snapshot().is_empty(), "another frame replaces");
        arm(8);
        assert!(snapshot().is_empty());
        disarm();
    }
}
