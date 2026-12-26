//! The browser's code against the C library's.

use super::{bulk, stream, zstd_safe::CParameter};
use std::io::{Read, Write};

fn raw() -> Vec<u8> {
    (0..200_000u32).flat_map(|i| (i % 251 * 7).to_le_bytes()).collect()
}

#[test]
fn each_side_reads_the_others_frames() {
    for raw in [Vec::new(), b"short".to_vec(), raw()] {
        let ours = bulk::compress(&raw, 3).unwrap();
        let theirs = zstd::bulk::compress(&raw, 3).unwrap();
        assert_eq!(zstd::stream::decode_all(&ours[..]).unwrap(), raw);
        assert_eq!(bulk::decompress(&theirs, raw.len()).unwrap(), raw);
        assert_eq!(stream::decode_all(&theirs[..]).unwrap(), raw);
        assert_eq!(bulk::decompress(&ours, raw.len()).unwrap(), raw);
    }
}

#[test]
fn a_repetitive_buffer_shrinks() {
    let raw = raw();
    assert!(bulk::compress(&raw, 3).unwrap().len() * 4 < raw.len());
}

#[test]
fn a_frame_over_the_capacity_is_refused() {
    let frame = zstd::bulk::compress(&raw(), 3).unwrap();
    assert!(bulk::decompress(&frame, raw().len() - 1).is_err());
    let mut small = vec![0u8; 100];
    assert!(bulk::decompress_to_buffer(&frame, &mut small[..]).is_err());
}

#[test]
fn a_vec_takes_the_length_of_what_was_written() {
    let raw = raw();
    let mut out = Vec::with_capacity(raw.len() + 64);
    let n = bulk::decompress_to_buffer(&zstd::bulk::compress(&raw, 3).unwrap(), &mut out).unwrap();
    assert_eq!((n, &out), (raw.len(), &raw));
}

#[test]
fn a_wrong_checksum_is_refused() {
    let mut frame = bulk::compress(&raw(), 3).unwrap();
    assert_ne!(frame[4] & 4, 0, "the header says it has a checksum");
    *frame.last_mut().unwrap() ^= 1;
    assert!(bulk::decompress(&frame, raw().len()).is_err());
    let mut out = vec![0u8; raw().len()];
    assert!(bulk::decompress_to_buffer(&frame, &mut out[..]).is_err());
}

#[test]
fn a_cut_frame_is_refused() {
    let frame = bulk::compress(&raw(), 3).unwrap();
    for keep in [0, 3, 8, frame.len() / 2, frame.len() - 1] {
        assert!(stream::decode_all(&frame[..keep]).is_err(), "{keep} bytes");
    }
}

#[test]
fn a_single_frame_leaves_what_follows_it() {
    let mut two = zstd::bulk::compress(b"first", 3).unwrap();
    let one = two.len();
    two.extend(bulk::compress(b"second", 3).unwrap());
    let mut decoder = stream::read::Decoder::new(&two[..]).unwrap().single_frame();
    decoder.window_log_max(27).unwrap();
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).unwrap();
    assert_eq!(out, b"first");
    let rest = decoder.finish();
    assert_eq!(rest.buffer().len() + rest.get_ref().len(), two.len() - one);
    assert_eq!(stream::decode_all(&two[..]).unwrap(), b"firstsecond");
}

#[test]
fn a_reused_compressor_and_an_encoder_write_whole_frames() {
    let mut compressor = bulk::Compressor::new(3).unwrap();
    compressor.set_parameter(CParameter::ChecksumFlag(true)).unwrap();
    let mut inflate = bulk::Decompressor::new().unwrap();
    let mut frame = vec![0u8; 4096];
    let mut out = vec![0u8; 4096];
    for raw in [&b"one"[..], b"another"] {
        let n = compressor.compress_to_buffer(raw, &mut frame[..]).unwrap();
        let n = inflate.decompress_to_buffer(&frame[..n], &mut out[..]).unwrap();
        assert_eq!(&out[..n], raw);
    }
    let mut encoder = stream::Encoder::new(Vec::new(), 1).unwrap();
    encoder.set_pledged_src_size(Some(6)).unwrap();
    encoder.include_checksum(true).unwrap();
    encoder.write_all(b"stream").unwrap();
    assert_eq!(zstd::stream::decode_all(&encoder.finish().unwrap()[..]).unwrap(), b"stream");
}
