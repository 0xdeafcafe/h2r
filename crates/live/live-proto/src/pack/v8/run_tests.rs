use super::*;
use crate::samples;

fn runs(frames: &[Frame]) -> Vec<u8> {
    let mut w = RunWriter::default();
    for f in frames {
        w.push(f, None, false).unwrap();
    }
    w.finish()
}

fn read(bytes: &[u8], n: usize) -> Vec<Frame> {
    let got = read_runs(bytes, n as u64).unwrap();
    got.into_iter().map(|d| d.frame).collect()
}

fn quantized(frames: &[Frame]) -> Vec<Frame> {
    frames.iter().map(|f| quantize(f).unwrap()).collect()
}

/// What the same frames take as version 9 records in a container.
fn records_of(frames: &[Frame]) -> usize {
    let mut e = Encoder::with_version(0, u64::MAX, LIVE_VERSION).unwrap();
    let mut out = Vec::new();
    for f in frames {
        push_record(&mut out, &e.encode(f).unwrap().0);
    }
    out.len()
}

#[test]
fn a_run_reads_back_and_spends_nothing_between_frames() {
    for frames in [
        samples::multiplayer_30hz(150, 0.02),
        samples::campaign(60),
        samples::multiplayer(1),
    ] {
        let bytes = runs(&frames);
        assert_eq!(read(&bytes, frames.len()), quantized(&frames));
        // At least the record length, head, sequence and tick step, and the
        // five byte flush, of each delta.
        let saved = records_of(&frames) as i64 - bytes.len() as i64;
        let deltas = frames.len() as i64 - 1;
        println!(
            "{} frames: {} bytes, {saved} saved",
            frames.len(),
            bytes.len()
        );
        assert!(
            saved >= 6 * deltas - 16,
            "{saved} bytes over {deltas} deltas"
        );
    }
}

#[test]
fn a_run_starts_over_where_a_live_stream_would() {
    let mut frames = samples::multiplayer_30hz(12, 0.0);
    frames[3].cut = Some(12);
    frames[6].game_id = "0".repeat(32);
    for f in &mut frames[7..] {
        f.game_id = "0".repeat(32);
    }
    frames[9].tick = frames[8].tick;
    let mut w = RunWriter::default();
    let mut travel = BTreeMap::new();
    travel.insert(7, MachinePosition { i: 7, p: 9 });
    for (i, f) in frames.iter().enumerate() {
        w.push(f, Some(&travel), i == 10).unwrap();
    }
    let got = read_runs(&w.finish(), 12).unwrap();
    let keys: Vec<usize> = (0..12).filter(|&i| got[i].keyframe).collect();
    assert_eq!(keys, [0, 3, 6, 10]);
    for (d, f) in got.iter().zip(&frames) {
        assert_eq!(d.machine_baseline, d.keyframe);
        let mut want = quantize(f).unwrap();
        if d.keyframe {
            want.machine_positions = vec![MachinePosition { i: 7, p: 9 }];
        }
        assert_eq!(d.frame, want);
    }
}

#[test]
fn a_frame_that_does_not_pack_is_left_out_and_spoils_nothing() {
    let frames = samples::multiplayer_30hz(9, 0.02);
    let mut w = RunWriter::default();
    let mut bad = frames[4].clone();
    bad.players[2].pos[0] = f64::NAN;
    assert!(w.push(&bad, None, false).is_err());
    for (i, f) in frames.iter().enumerate() {
        if i == 4 {
            assert!(w.push(&bad, None, false).is_err());
        } else {
            w.push(f, None, false).unwrap();
        }
    }
    let mut want = quantized(&frames);
    want.remove(4);
    assert_eq!(read(&w.finish(), 8), want);
    assert_eq!(RunWriter::default().finish(), Vec::<u8>::new());
}

#[test]
fn damaged_runs_are_refused() {
    let frames = samples::multiplayer_30hz(5, 0.02);
    let good = runs(&frames);
    for n in 1..good.len() {
        assert!(read_runs(&good[..n], 5).is_err(), "prefix {n}");
    }
    // Not the frames the header says.
    assert!(read_runs(&good, 4).is_err());
    assert!(read_runs(&good, 6).is_err());
    assert!(read_runs(&[], 1).is_err());
    let mut long = good.clone();
    long.push(0);
    assert!(read_runs(&long, 5).is_err());
    // A flipped byte never panics or runs away, whatever it decodes to.
    for i in 0..good.len() {
        let mut bytes = good.clone();
        bytes[i] ^= 0x40;
        let _ = read_runs(&bytes, 5);
    }
}
