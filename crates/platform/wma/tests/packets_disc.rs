//! A stream decoded a packet at a time from `asf_packets`, as the sound
//! feed's codec reader does (`sound_clips::ChunkReader`), is the whole-file
//! decode exactly. Ignored: it reads the owner's retail disc by absolute path
//! and nothing from it is stored in the repository. Run with
//! `cargo xtask test -p wma --test packets_disc -- --ignored`.
use std::path::Path;
use std::sync::Arc;

const ISO: &str = "/Users/afr/Source/github.com/0xdeafcafe/h2recomp/disc/halo2.iso";

#[test]
#[ignore = "needs the retail disc"]
fn packet_at_a_time_matches_the_whole_decode() {
    let disc = asf::disc::Disc::open(Path::new(ISO)).unwrap();
    let xbe = disc.read_xbe().unwrap();
    let image = wma::VerifiedImage::load(&xbe).unwrap();
    let tables = Arc::new(wma::Tables::load(&image).unwrap());
    // Both CBR profiles, a variable block size stream and a zero-frame
    // reservoir packet (the streams tests/oracle_disc.rs checks).
    for index in [0, 5, 38, 154] {
        let bytes = disc.read_stream(index).unwrap();
        let whole = wma::decode_asf(&tables, &bytes, 128 * 1024 * 1024).unwrap();
        let split = wma::asf_packets(&bytes).unwrap();
        assert_eq!(split.packets.len(), whole.packets, "stream {index} packets");
        let mut decoder = wma::Decoder::new_shared(Arc::clone(&tables), split.format).unwrap();
        let mut pcm = Vec::new();
        for packet in &split.packets {
            pcm.extend(decoder.push(packet).unwrap());
        }
        pcm.extend(decoder.finish().unwrap());
        assert_eq!(decoder.frames, split.declared_frames, "stream {index} frames");
        assert!(pcm == whole.pcm, "stream {index}: packetwise PCM differs");
    }
}
