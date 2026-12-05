//! Decodes every sound permutation stored in Halo 3's guardian.map on the
//! user's own disc. Skips (passes with a note) when `disc/halo3.iso` is
//! absent; nothing from the disc is in the repository.

mod common;

use xma::{Decoder, FRAME_SAMPLES, Format, PACKET_BYTES};

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn guardian_sounds_decode() {
    let Some(map) = common::read_map("guardian") else {
        eprintln!("skipped: no disc/halo3.iso");
        return;
    };
    let perms = common::local_permutations(&map);
    assert!(perms.len() > 100, "found {} permutations", perms.len());
    let (mut mono, mut stereo, mut packets) = (0, 0, 0);
    for p in &perms {
        let what = format!("resource {} permutation {}", p.resource, p.index);
        assert_eq!(p.data.len() % PACKET_BYTES, 0, "{what}");
        let format = Format { channels: p.channels, sample_rate: common::sample_rate(p.rate_index) };
        let mut d = Decoder::new(&format).unwrap();
        for packet in p.data.chunks(PACKET_BYTES) {
            d.push_packet(packet).unwrap_or_else(|e| panic!("{what}: {e}"));
        }
        packets += p.data.len() / PACKET_BYTES;
        let frames = d.frames_decoded();
        let trimmed: usize = d.trims().iter().map(|t| usize::from(t.start) + usize::from(t.end)).sum();
        let end_trim: usize = d.trims().iter().map(|t| usize::from(t.end)).sum();
        let pcm = d.finish();

        // The chunks' buffer ends add up to every decoded sample but the
        // end trim (the 512-sample warm-up frame is counted); the
        // permutation's sample size leaves out the first chunk's buffer start.
        assert_eq!(frames * FRAME_SAMPLES - end_trim, p.buffer_end as usize, "{what}");
        assert_eq!(p.buffer_end - p.buffer_start, p.sample_size, "{what}");
        assert_eq!(pcm.frames(), frames * FRAME_SAMPLES - trimmed, "{what}");
        let peak = pcm.samples.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak > 1e-3, "{what}: silent (peak {peak})");
        assert!(pcm.samples.iter().all(|s| s.is_finite()), "{what}");
        match p.channels {
            1 => mono += 1,
            _ => stereo += 1,
        }
    }
    eprintln!("{} permutations ({mono} mono, {stereo} stereo), {packets} packets", perms.len());
    assert!(mono > 0 && stereo > 0);
}

/// `decode` on the whole buffer and packet-at-a-time decoding agree.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn whole_buffer_and_streaming_agree() {
    let Some(map) = common::read_map("guardian") else {
        eprintln!("skipped: no disc/halo3.iso");
        return;
    };
    let perms = common::local_permutations(&map);
    let p = perms.iter().find(|p| p.channels == 2).expect("a stereo permutation");
    let format = Format { channels: 2, sample_rate: common::sample_rate(p.rate_index) };
    let whole = xma::decode(&p.data, &format).unwrap();
    let mut d = Decoder::new(&format).unwrap();
    let mut streamed = Vec::new();
    for packet in p.data.chunks(PACKET_BYTES) {
        d.push_packet(packet).unwrap();
        streamed.extend(d.take_samples());
    }
    streamed.extend(d.finish().samples);
    assert_eq!(whole.samples, streamed);
}
