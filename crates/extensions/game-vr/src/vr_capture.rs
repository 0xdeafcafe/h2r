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

use agent_proto::VrCaptureReply;

/// What a readback answers with: the frame's size and RGBA8 rows.
pub type ReadbackResult = Result<((u32, u32), Vec<u8>), String>;

/// Where the answer lands for the method's deferred reply.
pub type Slot = Arc<Mutex<Option<Result<VrCaptureReply, String>>>>;

/// One armed capture.
pub struct Ask {
    view: View,
    path: PathBuf,
    slot: Slot,
    /// Frames already tried whose read a newer one overtook.
    tries: u32,
}

/// How many overtaken reads a capture rides on to the next frame before it
/// answers the error. The eye stream reads every frame through the same
/// three-deep ring, so a capture's read is often overtaken.
pub const MAX_TRIES: u32 = 8;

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

/// Arms a capture of `view` to `path`; the slot fills when a frame answers.
/// Refused while another is armed and not yet taken.
pub fn arm(view: View, path: PathBuf) -> Result<Slot, String> {
    let mut ask = held();
    if ask.is_some() {
        return Err("a vr.capture is already waiting for its frame".into());
    }
    let slot = Slot::default();
    *ask = Some(Ask { view, path, slot: Arc::clone(&slot), tries: 0 });
    Ok(slot)
}

/// Whether a capture is waiting for the next sealed frame.
pub fn pending() -> bool {
    held().is_some()
}

/// Takes the armed capture for the frame being read back.
pub fn take() -> Option<Ask> {
    held().take()
}

/// Forgets an armed capture no frame has taken (its method gave up).
pub fn cancel(slot: &Slot) {
    let mut ask = held();
    if ask.as_ref().is_some_and(|a| Arc::ptr_eq(&a.slot, slot)) {
        *ask = None;
    }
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
    /// back for the next frame, up to [`MAX_TRIES`] times.
    pub fn answer(mut self, present: u64, result: &ReadbackResult) {
        if let Err(why) = result
            && why.contains("newer picture")
            && self.tries < MAX_TRIES
        {
            self.tries += 1;
            let mut ask = held();
            if ask.is_none() {
                *ask = Some(self);
                return;
            }
        }
        let done = (|| {
            let (size, rgba) = result.as_ref().map_err(Clone::clone)?;
            let ((w, h), pixels) = crop(self.view, *size, rgba)
                .ok_or_else(|| format!("the frame ({}x{}) is not two eyes side by side", size.0, size.1))?;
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
            })
        })();
        *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4x2 RGBA: pixel values 0..8 in the red channel.
    fn frame() -> Vec<u8> {
        (0..8u8).flat_map(|i| [i, 0, 0, 255]).collect()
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
        assert!(crop(View::Right, (4, 3), &f).is_none(), "size and pixels disagree");
    }

    #[test]
    fn an_eye_asker_alone_gets_its_png_and_a_failed_read_fills_the_slot_with_why() {
        static SERIAL: Mutex<()> = Mutex::new(());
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
}
