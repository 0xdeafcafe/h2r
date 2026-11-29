//! Positioned mix-ins as spatial objects (docs/audio/audio.md, "Spatial
//! output"): which mix-in gets a slot, what the slot carries, and that the
//! stereo fold of a wide render is the stereo render.

use audio::dsound::{MixIn, Source3d, Vec3, pan_gains};
use audio::objects::{self, OBJECT_TRIM, frame_width};
use audio::{Mixer, SoundBuffer, Synth, WaveFormat};

const RATE: u32 = 8000;
const BLOCK: usize = 64;
/// Halo 2's 3D routing for a mix-in, less the reverb send.
const CROSSTALK: [(u32, i32); 4] = [(6, 0), (8, 0), (7, 0), (9, 0)];

fn tone() -> SoundBuffer {
    let pcm: Vec<u8> = [16384i16; 256].iter().flat_map(|s| s.to_le_bytes()).collect();
    SoundBuffer::from_data(WaveFormat::pcm16(1, RATE).unwrap(), pcm).unwrap()
}

/// A positioned mix-in on FX send `bin` at `position`, with a looping
/// voice feeding it when `fed`.
fn positioned(m: &mut Mixer, bin: u32, position: Vec3, fed: bool) {
    let mut mix = MixIn::new(bin);
    mix.set_mix_bins(Some(CROSSTALK.to_vec()));
    mix.set_source_3d(Some(Source3d {
        position,
        rolloff_factor: 0.0,
        ..Default::default()
    }));
    mix.play();
    m.add_mix_in(mix);
    if fed {
        let id = m.add_buffer(tone());
        let b = m.buffer_mut(id).unwrap();
        b.set_mix_bins(Some(vec![(bin, 0)]));
        b.play(true);
    }
}

/// Music: a plain stereo voice, never an object.
fn music(m: &mut Mixer) {
    let id = m.add_buffer(tone());
    let b = m.buffer_mut(id).unwrap();
    b.set_volume(-600);
    b.play(true);
}

fn scene(slots: usize) -> Mixer {
    let mut m = Mixer::new(RATE);
    m.set_object_slots(slots);
    music(&mut m);
    positioned(&mut m, 0x17, Vec3::new(5.0, 0.0, 0.0), true);
    positioned(&mut m, 0x18, Vec3::new(0.0, 0.0, 5.0), false);
    positioned(&mut m, 0x19, Vec3::new(-3.0, 4.0, 0.0), true);
    m
}

fn wide(m: &mut Mixer, frames: usize) -> Vec<f32> {
    let mut out = vec![9.0; frames * m.frame_width()];
    m.render_wide(&mut out, None);
    out
}

#[test]
fn a_fed_positioned_mix_in_takes_a_slot_and_an_idle_one_none() {
    let mut m = scene(4);
    let _ = wide(&mut m, BLOCK);
    let slots = m.object_assignments();
    assert_eq!(slots.len(), 4);
    // Ids in creation order: music 1, mix-ins 2, 4 (fed by 5) and the
    // unfed 0x18 one in between.
    let taken: Vec<u32> = slots.iter().flatten().copied().collect();
    assert_eq!(taken.len(), 2, "{slots:?}");
    assert_eq!(slots[2..], [None, None]);
}

#[test]
fn an_object_carries_its_signal_and_direction_and_leaves_the_bed() {
    let mut m = Mixer::new(RATE);
    m.set_object_slots(2);
    positioned(&mut m, 0x17, Vec3::new(5.0, 0.0, 0.0), true);
    let out = wide(&mut m, BLOCK);
    let w = frame_width(2);
    for frame in out.chunks_exact(w) {
        // Nothing in the bed: the crosstalk bins all went to the object.
        assert_eq!(&frame[..2], &[0.0, 0.0]);
        // 0.5 in, every crosstalk bin at unity: the per-ear level, trimmed.
        assert!((frame[2] - 0.5 * OBJECT_TRIM).abs() < 1e-6, "{frame:?}");
        // Hard right in the listener's frame.
        assert_eq!(&frame[3..6], &[1.0, 0.0, 0.0]);
        // The second slot is empty and points ahead.
        assert_eq!(&frame[6..], &[0.0, 0.0, 0.0, 1.0]);
    }
}

#[test]
fn the_stereo_fold_of_a_wide_render_is_the_stereo_render() {
    let mut objects = scene(4);
    let mut stereo = scene(0);
    for _ in 0..8 {
        let w = wide(&mut objects, BLOCK);
        let mut folded = vec![0.0; BLOCK * 2];
        objects::downmix(&w, objects.frame_width(), &mut folded);
        let mut plain = vec![0.0; BLOCK * 2];
        stereo.render(&mut plain);
        for (a, b) in folded.iter().zip(&plain) {
            assert!((a - b).abs() < 1e-5, "{a} vs {b}");
        }
    }
    // And the pan in it is the stereo pan law's.
    let (pl, pr) = pan_gains(1.0);
    let mut m = Mixer::new(RATE);
    m.set_object_slots(1);
    positioned(&mut m, 0x17, Vec3::new(5.0, 0.0, 0.0), true);
    let w = wide(&mut m, 4);
    let mut folded = vec![0.0; 8];
    objects::downmix(&w, frame_width(1), &mut folded);
    assert!((folded[0] - 0.5 * pl).abs() < 1e-6 && (folded[1] - 0.5 * pr).abs() < 1e-6);
}

#[test]
fn past_the_last_slot_a_mix_in_stays_in_the_bed() {
    let mut m = scene(1);
    let out = wide(&mut m, BLOCK);
    assert_eq!(m.object_assignments().iter().flatten().count(), 1);
    let w = frame_width(1);
    // The music and the second fed mix-in are in the bed; the first is on
    // the slot.
    let frame = &out[(BLOCK - 1) * w..];
    assert!(frame[0].abs() > 0.1 && frame[1].abs() > 0.1, "{frame:?}");
    assert!(frame[2].abs() > 0.1, "{frame:?}");
}

#[test]
fn a_deferred_wide_mix_equals_the_inline_one() {
    let mut inline = scene(4);
    let mut split = scene(4);
    let mut synth = Synth::new();
    for block in 0..12 {
        if block == 6 {
            // A new sound mid-run takes the next free slot in both.
            for m in [&mut inline, &mut split] {
                positioned(m, 0x1a, Vec3::new(0.0, -2.0, -2.0), true);
            }
        }
        let a = wide(&mut inline, BLOCK);
        let job = split.prepare_job(BLOCK, false);
        assert_eq!(job.width(), frame_width(4));
        let mut b = vec![7.0; BLOCK * job.width()];
        synth.mix_wide(job, &mut b, None);
        assert_eq!(a, b, "block {block}");
        assert_eq!(inline.object_assignments(), split.object_assignments());
    }
}

#[test]
fn no_slots_is_the_stereo_render() {
    let mut a = scene(0);
    let mut b = scene(0);
    assert_eq!(a.frame_width(), 2);
    let w = wide(&mut a, BLOCK);
    let mut s = vec![0.0; BLOCK * 2];
    b.render(&mut s);
    assert_eq!(w, s);
}
