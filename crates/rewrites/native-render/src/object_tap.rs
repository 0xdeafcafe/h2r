//! A tap on the objects stage's encode for one armed object
//! (`render.object`'s `gpu` stage, docs/extensions/agent/agent-api-render-checks.md,
//! "render.object"). Nothing is recorded until [`arm`] names a handle; the
//! encode ([`crate::object_program_gpu::LitObjects::draws_with_view`]) then
//! notes, for each planned draw of that object, the packet it made or why it
//! made none. A pass that fails notes the reason against every armed draw it
//! held. The records are the last encode of each pass, kept until the next
//! encode of the same pass replaces them.

use std::cell::RefCell;
use std::sync::Mutex;

/// One planned draw of the armed object and what the encode did with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawTap {
    /// The pass that encoded it: `objects:view0:opaque` or
    /// `objects:view0:late` (`:mirror` after it in the ocean's mirror).
    pub pass: String,
    /// The pass's target size in texels.
    pub target: (u32, u32),
    pub part: usize,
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
    pub color_writes: u32,
    pub stencil: bool,
    pub stipple: bool,
}

struct Tap {
    armed: Option<u32>,
    draws: Vec<DrawTap>,
}

static TAP: Mutex<Tap> = Mutex::new(Tap { armed: None, draws: Vec::new() });

thread_local! {
    static PASS: RefCell<Option<String>> = const { RefCell::new(None) };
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

/// Names the pass this thread encodes next (`None` clears it).
pub fn set_pass(label: Option<String>) {
    PASS.with(|p| *p.borrow_mut() = label);
}

/// The pass label set on this thread.
pub fn pass_label() -> String {
    PASS.with(|p| p.borrow().clone()).unwrap_or_else(|| "objects".to_owned())
}

/// Starts an encode of `label`: the records of its last encode go.
pub fn begin(label: &str) {
    let mut t = tap();
    if t.armed.is_some() {
        t.draws.retain(|d| d.pass != label);
    }
}

/// Keeps a record.
pub fn note(draw: DrawTap) {
    tap().draws.push(draw);
}

/// Marks the records of the encode `label` as dropped for `reason`.
pub fn drop_pass(label: &str, reason: &str) {
    for d in tap().draws.iter_mut().filter(|d| d.pass == label) {
        d.outcome = "dropped".to_owned();
        d.reason = Some(reason.to_owned());
        d.packets = 0;
    }
}

/// Marks the records of the encode `label` as encoded: one packet per range.
pub fn encoded_pass(label: &str) {
    for d in tap().draws.iter_mut().filter(|d| d.pass == label) {
        d.outcome = "encoded".to_owned();
        d.reason = None;
        d.packets = d.ranges.len();
    }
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
    fn records_only_while_armed_and_a_later_encode_replaces_the_last() {
        disarm();
        arm(7);
        assert_eq!(armed(), Some(7));
        begin("objects:view0:opaque");
        note(DrawTap { pass: "objects:view0:opaque".into(), outcome: "encoded".into(), packets: 2, ..Default::default() });
        note(DrawTap { pass: "objects:view0:late".into(), outcome: "encoded".into(), ..Default::default() });
        drop_pass("objects:view0:opaque", "object pipeline pending or invalid");
        let s = snapshot();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].outcome, "dropped");
        assert_eq!(s[0].packets, 0);
        assert_eq!(s[0].reason.as_deref(), Some("object pipeline pending or invalid"));
        assert_eq!(s[1].outcome, "encoded");
        begin("objects:view0:opaque");
        assert_eq!(snapshot().len(), 1, "the pass's last encode goes at the next");
        arm(8);
        assert!(snapshot().is_empty(), "arming another handle drops the records");
        disarm();
        begin("x");
        assert!(snapshot().is_empty());
    }
}
