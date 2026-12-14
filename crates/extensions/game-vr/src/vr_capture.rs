//! `vr.capture`: the eye targets as a PNG (docs/extensions/agent/agent-api-input.md).
//!
//! The method arms one ask ([`arm`]); at the next sealed frame
//! [`crate::frame_writer`]'s readback takes it ([`take`]) and adds the eye
//! stream's asker, so the frame owner reads the two eye targets side by
//! side at their own size. The answer ([`Ask::answer`]) crops the half a
//! view names, encodes the PNG, and fills the slot the method's deferred
//! reply polls.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration};
use timeline::host_clock::Instant;

use agent_proto_vr::VrCaptureReply;

/// What a readback answers with: the frame's size and RGBA8 rows.
pub type ReadbackResult = Result<((u32, u32), Vec<u8>), String>;

/// Where the answer lands for the method's deferred reply.
pub type Slot = Arc<Mutex<Option<Result<VrCaptureReply, String>>>>;

/// One armed capture.
pub struct Ask {
    view: View,
    path: PathBuf,
    /// The longest side the PNG may have (0: the eyes' own size).
    max_px: u32,
    slot: Slot,
    /// Frames already tried whose read a newer one overtook.
    tries: u32,
    /// Past this the ask is answered with a timeout wherever it is: armed,
    /// put back, or read back ([`WAIT`] after [`arm`]).
    deadline: Instant,
    /// The slot is filled ([`Ask::answer`]); a drop before that fills it.
    answered: bool,
}

impl Ask {
    /// Whether the method that armed this ask still waits on its slot (its
    /// deferred reply holds clones). A method that timed out has let go.
    fn awaited(&self) -> bool {
        Arc::strong_count(&self.slot) > 1
    }

    fn expired(&self, now: Instant) -> bool {
        now >= self.deadline
    }

    /// Answers the ask that outlived its [`WAIT`], with the last thing
    /// that held it back.
    fn time_out(mut self, last: Option<&str>) {
        let why = match last {
            Some(last) => format!("no eye frame was read in {} s (last: {last})", WAIT.as_secs()),
            None => format!("no eye frame was read in {} s", WAIT.as_secs()),
        };
        self.fill(Err(why));
    }

    fn fill(&mut self, done: Result<VrCaptureReply, String>) {
        self.answered = true;
        *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(done);
    }
}

impl Drop for Ask {
    /// An ask lost on its way (its readback dropped before answering) tells
    /// the method why, instead of leaving it silent until its own timeout.
    fn drop(&mut self) {
        if !self.answered {
            self.fill(Err("the eye read was dropped before it answered".into()));
        }
    }
}

/// How many overtaken reads a capture rides on to the next frame before it
/// answers the error. The eye stream reads every frame through the same
/// three-deep ring, so a capture's read is often overtaken.
pub const MAX_TRIES: u32 = 8;

/// How long a capture waits for its frame, from [`arm`]: the method's
/// deferred reply answers by then, and an ask still held anywhere after
/// it is answered with a timeout the next time a frame meets it.
pub const WAIT: Duration = Duration::from_secs(15);

/// What a read answers with that the next frame may not: the ring of
/// reads in flight is momentarily full (the eye stream's reads hold it),
/// the draw read was not the immersive one (a frame drawn between
/// poses, a stream reconnecting), or the frame was replaced by a newer one
/// before it was presented (`native_render::stage::Readback`'s drop, as the
/// render thread skips a sealed frame a newer one overtook), or the GPU's cap
/// of eye frames in flight skipped it (`native_render::eye_flight`). The ask waits
/// for a later frame until its [`WAIT`] is up, with no count.
fn passing(why: &str) -> bool {
    why.contains("ring is full")
        || why.contains("not the immersive one")
        || why.contains("replaced by a newer one")
        || why.contains("eye frame skipped")
}

/// Which part of the side-by-side eye targets is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Eyes,
    Left,
    Right,
}

impl View {
    pub fn parse(name: &str) -> Option<View> {
        match name {
            "eyes" => Some(View::Eyes),
            "left" => Some(View::Left),
            "right" => Some(View::Right),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            View::Eyes => "eyes",
            View::Left => "left",
            View::Right => "right",
        }
    }
}

static ASK: Mutex<Option<Ask>> = Mutex::new(None);

fn held() -> std::sync::MutexGuard<'static, Option<Ask>> {
    ASK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Arms a capture of `view` to `path`; the slot fills when a frame answers,
/// or with a timeout once [`WAIT`] is up. Refused while another is armed,
/// not yet taken and still in its wait.
pub fn arm(view: View, path: PathBuf) -> Result<Slot, String> {
    arm_for(view, path, 0, WAIT)
}

/// [`arm`], the PNG shrunk until its longer side is at most `max_px`
/// ([`shrink`]; 0 keeps the eyes' size).
pub fn arm_shrunk(view: View, path: PathBuf, max_px: u32) -> Result<Slot, String> {
    arm_for(view, path, max_px, WAIT)
}

fn arm_for(view: View, path: PathBuf, max_px: u32, wait: Duration) -> Result<Slot, String> {
    let now = Instant::now();
    let mut ask = held();
    // An ask whose method gave up (it timed out while the ask's read was in
    // flight and the overtaken read put it back), or whose wait is over, is
    // no one's: it must not keep a new capture out.
    if ask.as_ref().is_some_and(|a| a.awaited() && !a.expired(now)) {
        return Err("a vr.capture is already waiting for its frame".into());
    }
    let slot = Slot::default();
    let old = ask.replace(Ask { view, path, max_px, slot: Arc::clone(&slot), tries: 0, deadline: now + wait, answered: false });
    drop(ask);
    if let Some(old) = old {
        old.time_out(None);
    }
    Ok(slot)
}

/// Whether a capture is waiting for the next sealed frame.
pub fn pending() -> bool {
    held().is_some()
}

/// Takes the armed capture for the frame being read back. One whose
/// [`WAIT`] is up is answered with the timeout instead and not taken.
pub fn take() -> Option<Ask> {
    let ask = held().take()?;
    if ask.expired(Instant::now()) {
        ask.time_out(None);
        return None;
    }
    Some(ask)
}

/// Forgets an armed capture no frame has taken (its method gave up).
pub fn cancel(slot: &Slot) {
    let mut ask = held();
    if ask.as_ref().is_some_and(|a| Arc::ptr_eq(&a.slot, slot)) {
        *ask = None;
    }
}

/// The method's deferred reply, `waited` after it armed `slot`: the slot's
/// answer, or at [`WAIT`] the timeout (the armed ask is forgotten, so it
/// keeps no later capture out); `None` while it still waits. It answers by
/// `WAIT` whether or not a frame, a read or the eye stream ever meets the
/// ask again.
pub fn poll(slot: &Slot, waited: Duration) -> Option<Result<VrCaptureReply, String>> {
    if let Some(done) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
        return Some(done);
    }
    if waited < WAIT {
        return None;
    }
    cancel(slot);
    Some(Err(format!(
        "no frame was drawn with the eyes in {} s (is the game drawing, with a pose held?)",
        WAIT.as_secs()
    )))
}

/// `rgba` (`w` by `h`) shrunk by the least whole factor that brings its
/// longer side to at most `max_px`, each pixel the mean of its block (a
/// partial block at the right or bottom edge is dropped). `max_px` 0, or an
/// image already small enough, is returned as it is.
pub fn shrink((w, h): (u32, u32), rgba: Vec<u8>, max_px: u32) -> ((u32, u32), Vec<u8>) {
    let longest = w.max(h);
    if max_px == 0 || longest <= max_px || rgba.len() != (w as usize) * (h as usize) * 4 {
        return ((w, h), rgba);
    }
    let k = longest.div_ceil(max_px);
    let (nw, nh) = (w / k, h / k);
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0u32; 4];
            for dy in 0..k {
                let row = ((y * k + dy) * w + x * k) as usize * 4;
                for px in rgba[row..row + k as usize * 4].chunks_exact(4) {
                    for c in 0..4 {
                        sum[c] += u32::from(px[c]);
                    }
                }
            }
            let at = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                out[at + c] = (sum[c] / (k * k)) as u8;
            }
        }
    }
    ((nw, nh), out)
}

/// The two eyes of `eye` pixels each out of an inset atlas `rgba` of
/// `size` (`gfx::foveation::Warp`: the eyes side by side at its top left);
/// `None` when they do not fit.
pub fn periphery(size: (u32, u32), rgba: &[u8], eye: (u32, u32)) -> Option<((u32, u32), Vec<u8>)> {
    let (w, h) = (2 * eye.0, eye.1);
    if rgba.len() != (size.0 as usize) * (size.1 as usize) * 4 || w > size.0 || h > size.1 {
        return None;
    }
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for row in rgba.chunks_exact(size.0 as usize * 4).take(h as usize) {
        out.extend_from_slice(&row[..w as usize * 4]);
    }
    Some(((w, h), out))
}

/// The columns of `view` out of `rgba` (`w` by `h`, side-by-side eyes).
/// `None` when the frame is not two eyes wide (an even width).
pub fn crop(view: View, (w, h): (u32, u32), rgba: &[u8]) -> Option<((u32, u32), Vec<u8>)> {
    if rgba.len() != (w as usize) * (h as usize) * 4 {
        return None;
    }
    if view == View::Eyes {
        return Some(((w, h), rgba.to_vec()));
    }
    if w == 0 || w % 2 != 0 {
        return None;
    }
    let half = (w / 2) as usize;
    let from = if view == View::Left { 0 } else { half };
    let mut out = Vec::with_capacity(half * h as usize * 4);
    for row in rgba.chunks_exact(w as usize * 4) {
        out.extend_from_slice(&row[from * 4..(from + half) * 4]);
    }
    Some(((half as u32, h), out))
}

impl Ask {
    /// The frame read back for present `present`: crops, encodes, writes
    /// the PNG and fills the slot. A read a newer one overtook puts the ask
    /// back for the next frame, up to [`MAX_TRIES`] times; a read refused
    /// for a full ring or a draw that was not the immersive one
    /// ([`passing`]) puts it back until its [`WAIT`] is up, then answers
    /// the timeout. An ask whose method has gone is not put back.
    pub fn answer(mut self, present: u64, result: &ReadbackResult) {
        if let Err(why) = result {
            let again = (why.contains("newer picture") && self.tries < MAX_TRIES) || passing(why);
            if again && self.awaited() {
                if self.expired(Instant::now()) {
                    self.time_out(Some(why));
                    return;
                }
                self.tries += u32::from(why.contains("newer picture"));
                let mut ask = held();
                if ask.is_none() {
                    *ask = Some(self);
                    return;
                }
            }
        }
        let done = (|| {
            let (size, rgba) = result.as_ref().map_err(Clone::clone)?;
            // An inset frame (inset foveation) is an atlas: the eyes are
            // its left part, the insets a column beside them.
            #[cfg(feature = "gpu")]
            let eyes = native_render::immersive::answered_draw()
                .and_then(|draw| draw.layout)
                .filter(|w| w.has_inset() && w.src_size() == *size)
                .map(|w| w.render);
            #[cfg(not(feature = "gpu"))]
            let eyes: Option<(u32, u32)> = None;
            let (size, rgba) = match eyes {
                Some(eye) => periphery(*size, rgba, eye).ok_or_else(|| format!("the atlas ({}x{}) has no {}x{} eyes", size.0, size.1, eye.0, eye.1))?,
                None => (*size, rgba.clone()),
            };
            let ((w, h), pixels) = crop(self.view, size, &rgba)
                .ok_or_else(|| format!("the frame ({}x{}) is not two eyes side by side", size.0, size.1))?;
            let ((w, h), pixels) = shrink((w, h), pixels, self.max_px);
            let mut png = Vec::new();
            crate::png_out::encode_png(&mut png, &pixels, w, h).map_err(|e| format!("encoding the PNG: {e}"))?;
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::write(&self.path, &png).map_err(|e| format!("{}: {e}", self.path.display()))?;
            #[cfg(feature = "gpu")]
            let (epoch, pose_id) = native_render::immersive::answered_draw()
                .map_or((0, 0), |draw| (draw.sample.draw_pose.epoch, draw.sample.draw_pose.id));
            #[cfg(not(feature = "gpu"))]
            let (epoch, pose_id) = (0, 0);
            Ok(VrCaptureReply {
                path: self.path.display().to_string(),
                size: [w, h],
                view: self.view.name().to_owned(),
                present,
                epoch,
                pose_id,
                ..Default::default()
            })
        })();
        self.fill(done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The armed ask is a process global: the tests take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    /// 4x2 RGBA: pixel values 0..8 in the red channel.
    fn frame() -> Vec<u8> {
        (0..8u8).flat_map(|i| [i, 0, 0, 255]).collect()
    }

    #[test]
    fn a_shrunk_capture_averages_whole_blocks_down_to_the_longest_side() {
        // 5 x 4, longest 5, at most 2: a factor of 3 leaves 1 x 1, the mean
        // of the top-left 3 x 3 block.
        let rgba: Vec<u8> = (0..20u8).flat_map(|i| [i * 10, 0, 255, 255]).collect();
        let (size, out) = shrink((5, 4), rgba.clone(), 2);
        assert_eq!(size, (1, 1));
        let mean = [0u32, 1, 2, 5, 6, 7, 10, 11, 12].iter().map(|i| i * 10).sum::<u32>() / 9;
        assert_eq!(out, vec![mean as u8, 0, 255, 255]);
        // Already small enough, or no limit: as it was.
        assert_eq!(shrink((5, 4), rgba.clone(), 5), ((5, 4), rgba.clone()));
        assert_eq!(shrink((5, 4), rgba.clone(), 0), ((5, 4), rgba));
    }

    #[test]
    fn a_view_names_its_half_of_the_side_by_side_frame() {
        let f = frame();
        let reds = |v: &[u8]| v.chunks_exact(4).map(|p| p[0]).collect::<Vec<_>>();
        assert_eq!(reds(&crop(View::Eyes, (4, 2), &f).unwrap().1), [0, 1, 2, 3, 4, 5, 6, 7]);
        let (size, left) = crop(View::Left, (4, 2), &f).unwrap();
        assert_eq!((size, reds(&left)), ((2, 2), vec![0, 1, 4, 5]));
        assert_eq!(reds(&crop(View::Right, (4, 2), &f).unwrap().1), [2, 3, 6, 7]);
        assert!(crop(View::Left, (3, 2), &f[..24]).is_none(), "odd width: not two eyes");
        // An inset atlas's eyes are its top-left part.
        let ((w, h), eyes) = periphery((4, 2), &f, (1, 1)).unwrap();
        assert_eq!(((w, h), reds(&eyes)), ((2, 1), vec![0, 1]));
        assert!(periphery((4, 2), &f, (3, 1)).is_none(), "wider than the atlas");
        assert!(crop(View::Right, (4, 3), &f).is_none(), "size and pixels disagree");
    }

    #[test]
    fn an_eye_asker_alone_gets_its_png_and_a_failed_read_fills_the_slot_with_why() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        take();
        assert!(!pending());
        let dir = std::env::temp_dir().join(format!("h2-vr-capture-{}", std::process::id()));
        let path = dir.join("left.png");
        let slot = arm(View::Left, path.clone()).unwrap();
        assert!(pending());
        assert!(arm(View::Eyes, path.clone()).is_err(), "one at a time");
        take().expect("armed").answer(7, &Ok(((4, 2), frame())));
        assert!(!pending());
        let reply = slot.lock().unwrap().take().unwrap().unwrap();
        assert_eq!((reply.size, reply.present, reply.view.as_str()), ([2, 2], 7, "left"));
        assert!(std::fs::read(&path).unwrap().starts_with(b"\x89PNG"));
        let _ = std::fs::remove_dir_all(&dir);

        let slot = arm(View::Eyes, path).unwrap();
        take().unwrap().answer(8, &Err("the frame was replaced".into()));
        assert_eq!(slot.lock().unwrap().take().unwrap().unwrap_err(), "the frame was replaced");
        let slot = arm(View::Eyes, PathBuf::from("/nonexistent/x.png")).unwrap();
        cancel(&slot);
        assert!(!pending());

        // A read the eye stream overtook rides on to the next frame, up to
        // MAX_TRIES times, then answers the error.
        let slot = arm(View::Eyes, PathBuf::from("/nonexistent/y.png")).unwrap();
        let stale: ReadbackResult = Err("a newer picture was read first".into());
        for _ in 0..MAX_TRIES {
            take().expect("still armed").answer(9, &stale);
            assert!(pending(), "an overtaken read waits for the next frame");
            assert!(slot.lock().unwrap().is_none());
        }
        take().unwrap().answer(10, &stale);
        assert!(!pending());
        assert!(slot.lock().unwrap().take().unwrap().unwrap_err().contains("newer picture"));
    }

    /// A read refused for a full ring (the eye stream's reads hold it) or a
    /// draw that was not the immersive one waits for a later frame, past
    /// `MAX_TRIES`, and the next frame that reads answers it; once its wait
    /// is up the same refusal answers the timeout with the reason.
    #[test]
    fn a_capture_waits_for_a_ring_place_and_times_out_with_the_reason() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        take();
        let dir = std::env::temp_dir().join(format!("h2-vr-capture-ring-{}", std::process::id()));
        let path = dir.join("eyes.png");
        let full: ReadbackResult = Err("the readback ring is full".into());
        let slot = arm(View::Eyes, path.clone()).unwrap();
        for _ in 0..MAX_TRIES + 4 {
            take().expect("still armed").answer(3, &full);
            assert!(slot.lock().unwrap().is_none(), "a full ring is not the capture's answer");
        }
        take().expect("still armed").answer(4, &Err("the last draw was not the immersive one".into()));
        assert!(slot.lock().unwrap().is_none());
        for _ in 0..MAX_TRIES + 4 {
            take()
                .expect("still armed")
                .answer(4, &Err("the frame was replaced by a newer one before it was presented".into()));
            assert!(slot.lock().unwrap().is_none(), "a skipped frame is not the capture's answer");
        }
        take().expect("still armed").answer(5, &Ok(((4, 2), frame())));
        assert_eq!(slot.lock().unwrap().take().unwrap().unwrap().present, 5);
        drop(slot);

        // Past its wait, a full ring answers the timeout and why.
        let slot = arm(View::Eyes, path).unwrap();
        let mut ask = take().unwrap();
        ask.deadline = Instant::now();
        ask.answer(6, &full);
        assert!(!pending());
        let why = slot.lock().unwrap().take().unwrap().unwrap_err();
        assert!(why.contains("15 s") && why.contains("ring is full"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A frame the GPU's cap of eye frames in flight skipped re-arms the
    /// capture; the next drawn frame completes it, and past the wait the
    /// timeout names the skip.
    #[test]
    fn a_capture_skipped_by_the_eye_cap_takes_the_next_drawn_frame() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        take();
        let dir = std::env::temp_dir().join(format!("h2-vr-capture-cap-{}", std::process::id()));
        let path = dir.join("eyes.png");
        let skipped: ReadbackResult = Err("eye frame skipped: the GPU has its cap of eye frames in flight".into());
        let slot = arm(View::Eyes, path.clone()).unwrap();
        for _ in 0..MAX_TRIES + 4 {
            take().expect("still armed").answer(3, &skipped);
            assert!(slot.lock().unwrap().is_none(), "a skipped frame is not the capture's answer");
        }
        take().expect("still armed").answer(7, &Ok(((4, 2), frame())));
        assert_eq!(slot.lock().unwrap().take().unwrap().unwrap().present, 7);
        drop(slot);

        let slot = arm(View::Eyes, path).unwrap();
        let mut ask = take().unwrap();
        ask.deadline = Instant::now();
        ask.answer(8, &skipped);
        assert!(!pending());
        let why = slot.lock().unwrap().take().unwrap().unwrap_err();
        assert!(why.contains("15 s") && why.contains("eye frame skipped"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The method's reply answers by `WAIT` whatever became of the ask: one
    /// still armed (no frame took it), one whose read never answers (a
    /// reconnected eye stream left it in a dropped frame), one put back.
    /// None of them keeps the next capture out, and an ask past its wait
    /// is answered by the next frame that meets it.
    #[test]
    fn the_reply_answers_by_its_wait_and_a_stranded_ask_keeps_no_capture_out() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        take();
        // Armed, no frame takes it.
        let slot = arm(View::Eyes, PathBuf::from("/nonexistent/a.png")).unwrap();
        assert!(poll(&slot, Duration::from_secs(1)).is_none(), "still in its wait");
        assert!(poll(&slot, WAIT).unwrap().unwrap_err().contains("15 s"));
        assert!(!pending(), "the reply forgets its ask");
        drop(slot);

        // Taken, its read stranded (held, never answered).
        let slot = arm(View::Eyes, PathBuf::from("/nonexistent/b.png")).unwrap();
        let stranded = take().unwrap();
        assert!(poll(&slot, WAIT).unwrap().is_err());
        drop(slot);
        let next = arm(View::Eyes, PathBuf::from("/nonexistent/c.png")).expect("the stranded read keeps nothing out");
        drop(stranded);
        assert!(next.lock().unwrap().is_none(), "the old read's drop is not the new capture's answer");
        drop(take());
        drop(next);

        // An ask past its wait, still awaited, is answered by the next
        // frame instead of being read, and does not refuse a new capture.
        let slot = arm_for(View::Eyes, PathBuf::from("/nonexistent/d.png"), 0, Duration::ZERO).unwrap();
        assert!(take().is_none(), "past its wait: not read");
        assert!(slot.lock().unwrap().take().unwrap().unwrap_err().contains("15 s"));
        let old = arm_for(View::Eyes, PathBuf::from("/nonexistent/e.png"), 0, Duration::ZERO).unwrap();
        let new = arm(View::Eyes, PathBuf::from("/nonexistent/f.png")).expect("an ask past its wait refuses nothing");
        assert!(old.lock().unwrap().take().unwrap().unwrap_err().contains("15 s"));
        assert!(new.lock().unwrap().is_none());
        drop(take());
    }

    /// The sequence of a session: a capture answered, a pose with a new
    /// epoch and id, another capture answered; and the ways an ask is
    /// lost on the way, none of which may keep a later capture out or
    /// leave its method silent.
    #[test]
    fn a_capture_after_an_answered_one_and_after_a_lost_one_is_answered() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        take();
        let dir = std::env::temp_dir().join(format!("h2-vr-capture-seq-{}", std::process::id()));
        let path = dir.join("eyes.png");
        let answered = |slot: &Slot| slot.lock().unwrap().take();

        // Capture 1, answered (the pose's epoch 2, id 2).
        let slot = arm(View::Eyes, path.clone()).unwrap();
        take().expect("armed").answer(2, &Ok(((4, 2), frame())));
        assert!(answered(&slot).unwrap().is_ok());
        drop(slot);

        // A new pose, a new epoch and id (7, 7): capture 2 arms and is answered.
        let slot = arm(View::Eyes, path.clone()).expect("an answered capture leaves nothing armed");
        take().expect("armed").answer(7, &Ok(((4, 2), frame())));
        assert_eq!(answered(&slot).unwrap().unwrap().present, 7);
        drop(slot);

        // A capture that gave up while its read was in flight: the overtaken
        // read does not put it back, and a new capture arms and is answered.
        let slot = arm(View::Eyes, path.clone()).unwrap();
        let in_flight = take().expect("armed");
        cancel(&slot);
        drop(slot);
        in_flight.answer(8, &Err("a newer picture was read first".into()));
        assert!(!pending(), "no one waits on it: not put back");
        let slot = arm(View::Eyes, path.clone()).unwrap();
        take().expect("armed").answer(9, &Ok(((4, 2), frame())));
        assert_eq!(answered(&slot).unwrap().unwrap().present, 9);
        drop(slot);

        // A put-back ask whose method has gone does not refuse a new one.
        let slot = arm(View::Eyes, path.clone()).unwrap();
        let in_flight = take().unwrap();
        in_flight.answer(10, &Err("a newer picture was read first".into()));
        assert!(pending(), "its method still waits: put back for the next frame");
        drop(slot);
        let slot = arm(View::Eyes, path).expect("an abandoned ask does not block a new one");
        take().unwrap().answer(11, &Ok(((4, 2), frame())));
        assert_eq!(answered(&slot).unwrap().unwrap().present, 11);

        // An ask dropped unanswered (its readback lost) tells its method why.
        let slot = arm(View::Eyes, PathBuf::from("/nonexistent/z.png")).unwrap();
        drop(take().unwrap());
        assert!(answered(&slot).unwrap().unwrap_err().contains("dropped"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
