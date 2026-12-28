use std::f64::consts::TAU;

use super::*;

fn output(edit: &SampleEdit, raw: &[f32], block: usize) -> Vec<f32> {
    let mut processor = edit.processor(8192).unwrap();
    let latency = processor.latency() * 2;
    let mut buf = raw.to_vec();
    buf.resize(raw.len() + latency, 0.0);
    for chunk in buf.chunks_mut(block * 2) {
        processor.process(chunk);
    }
    buf.split_off(latency)
}

#[test]
fn pencil_sets_one_channel_and_interpolates_in_any_block_size() {
    let edit = SampleEdit::Draw {
        channel: SampleChannel::Right,
        points: vec![
            SamplePoint {
                frame: 1,
                value: 0.0,
            },
            SamplePoint {
                frame: 3,
                value: 1.0,
            },
        ],
    };
    let raw = vec![0.25; 10];
    let want = [0.25, 0.25, 0.25, 0.0, 0.25, 0.5, 0.25, 1.0, 0.25, 0.25];
    assert_eq!(output(&edit, &raw, 1), want);
    assert_eq!(output(&edit, &raw, 3), want);
    let part = edit.part(2, 4).unwrap();
    assert_eq!(output(&part, &raw[4..8], 2), want[4..8]);
}

#[test]
fn spectral_gain_has_no_change_at_zero_db() {
    let edit = SampleEdit::SpectralGain {
        from: 0,
        to: 16384,
        low_hz: 600.0,
        high_hz: 900.0,
        db: 0.0,
    };
    let raw: Vec<_> = (0..4096)
        .map(|i| (f64::from(i).sin() * 0.4) as f32)
        .collect();
    assert_eq!(output(&edit, &raw, 31), raw);
}

#[test]
fn spectral_gain_changes_the_selected_tone_and_time_only() {
    let edit = SampleEdit::SpectralGain {
        from: 4096,
        to: 12288,
        low_hz: 500.0,
        high_hz: 524.0,
        db: -120.0,
    };
    let tone = |i: usize, bin: f64| (TAU * bin * i as f64 / SIZE as f64).sin() as f32 * 0.5;
    let raw: Vec<_> = (0..16384)
        .flat_map(|i| [tone(i, 256.0), tone(i, 384.0)])
        .collect();
    let got = output(&edit, &raw, 31);
    assert_eq!(got, output(&edit, &raw, 1024));
    assert_eq!(got[..8192], raw[..8192]);
    assert_eq!(got[24576..], raw[24576..]);
    for (&[l, r], &[_, want_r]) in got[10240..22528]
        .as_chunks::<2>()
        .0
        .iter()
        .zip(raw[10240..22528].as_chunks::<2>().0)
    {
        assert!(l.abs() < 1e-5, "{l}");
        assert!((r - want_r).abs() < 1e-5, "{r} != {want_r}");
    }
    // The edit begins and ends where its unmodified audible boundary is.
    assert_eq!(got[8192], raw[8192]);
    assert_eq!(got[24574], raw[24574]);
}
