//! Compares our decode of guardian.map's sounds with FFmpeg's XMA2 decoder,
//! run as a separate process on files written to the temp directory (never
//! committed). Skips when the disc or `ffmpeg` is absent.
//!
//! FFmpeg ignores the frames' trim fields and drops 576 samples at the
//! start, so its output is ours delayed by 64 samples; the test finds the
//! offset and checks the overlap sample by sample.

mod common;

use std::path::Path;
use std::process::Command;

use xma::Format;

/// RIFF/WAVE with an XMA2WAVEFORMATEX header around the packets.
fn xma2_riff(data: &[u8], channels: u16, rate: u32) -> Vec<u8> {
    let mut fmt = Vec::new();
    for v in [0x166u16, channels] {
        fmt.extend(v.to_le_bytes());
    }
    fmt.extend(rate.to_le_bytes());
    fmt.extend((rate * u32::from(channels) * 2).to_le_bytes());
    for v in [2048u16, 16, 34, 1] {
        fmt.extend(v.to_le_bytes()); // block align, bits, extra size, streams
    }
    let mask: u32 = if channels == 1 { 4 } else { 3 };
    for v in [mask, 0, 2048, 0, 0, 0, 0] {
        fmt.extend(v.to_le_bytes()); // mask, samples, bytes/block, play, loop
    }
    fmt.extend([0u8, 4]); // loop count, encoder version
    fmt.extend(((data.len() / 2048) as u16).to_le_bytes());
    let mut riff = b"WAVEfmt ".to_vec();
    riff.extend((fmt.len() as u32).to_le_bytes());
    riff.extend(fmt);
    riff.extend(b"data");
    riff.extend((data.len() as u32).to_le_bytes());
    riff.extend(data);
    let mut out = b"RIFF".to_vec();
    out.extend((riff.len() as u32).to_le_bytes());
    out.extend(riff);
    out
}

fn ffmpeg_decode(dir: &Path, name: &str, riff: &[u8]) -> Option<Vec<f32>> {
    let input = dir.join(format!("{name}.wav"));
    let output = dir.join(format!("{name}.f32"));
    std::fs::write(&input, riff).ok()?;
    let ok = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&input)
        .args(["-f", "f32le"])
        .arg(&output)
        .status()
        .ok()?
        .success();
    assert!(ok, "ffmpeg failed on {name}");
    let bytes = std::fs::read(&output).ok()?;
    Some(bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect())
}

#[test]
#[ignore = "reads the Halo 3 disc and runs ffmpeg"]
fn matches_ffmpeg() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let Some(map) = common::read_map("guardian") else {
        eprintln!("skipped: no disc/halo3.iso");
        return;
    };
    let dir = std::env::temp_dir().join("xma-oracle");
    std::fs::create_dir_all(&dir).unwrap();
    let perms = common::local_permutations(&map);
    let mono = perms.iter().filter(|p| p.channels == 1).take(6);
    let stereo = perms.iter().filter(|p| p.channels == 2).take(3);
    let mut checked = 0;
    for p in mono.chain(stereo) {
        let name = format!("r{}_p{}", p.resource, p.index);
        let rate = common::sample_rate(p.rate_index);
        let ours = xma::decode(&p.data, &Format { channels: p.channels, sample_rate: rate }).unwrap();
        let theirs = ffmpeg_decode(&dir, &name, &xma2_riff(&p.data, p.channels, rate)).unwrap();
        let ch = usize::from(p.channels);
        let n_ours = ours.samples.len() / ch;
        let n_theirs = theirs.len() / ch;

        // Offset: theirs[i] == ours[i + lag].
        let probe = n_theirs.min(8192);
        let lag = (0..=1024usize)
            .filter(|lag| lag + probe <= n_ours)
            .min_by(|&a, &b| {
                let err = |lag: usize| -> f64 {
                    (0..probe * ch)
                        .map(|i| f64::from(theirs[i] - ours.samples[i + lag * ch]).powi(2))
                        .sum()
                };
                err(a).total_cmp(&err(b))
            })
            .unwrap();
        let n = n_theirs.min(n_ours - lag) * ch;
        let (mut signal, mut noise, mut worst) = (0f64, 0f64, 0f32);
        for i in 0..n {
            let d = theirs[i] - ours.samples[i + lag * ch];
            signal += f64::from(theirs[i]).powi(2);
            noise += f64::from(d).powi(2);
            worst = worst.max(d.abs());
        }
        let snr = 10.0 * (signal / noise.max(1e-30)).log10();
        eprintln!("{name}: {ch} ch, lag {lag}, {n} samples, SNR {snr:.1} dB, worst {worst:e}");
        assert_eq!(lag, 64, "{name}");
        assert!(snr > 100.0 && worst < 1e-4, "{name}: SNR {snr:.1} dB, worst {worst}");
        checked += 1;
    }
    assert!(checked >= 6);
}
