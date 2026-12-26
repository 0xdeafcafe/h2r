//! WAV files made here (no game data).
use super::*;

fn file(tag: u16, bits: u16, channels: u16, data: &[u8]) -> Vec<u8> {
    let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
    b.extend(tag.to_le_bytes());
    b.extend(channels.to_le_bytes());
    b.extend(8_000u32.to_le_bytes());
    b.extend([0; 6]);
    b.extend(bits.to_le_bytes());
    b.extend(b"data");
    b.extend((data.len() as u32).to_le_bytes());
    b.extend(data);
    b
}

#[test]
fn an_import_takes_the_widths_an_editor_writes() {
    let half = |tag, bits, data: &[u8]| Wave::import(&file(tag, bits, 1, data)).unwrap().pcm;
    assert_eq!(half(1, 8, &[128, 192]), [0, 16384]);
    assert_eq!(half(1, 24, &[0, 0, 0x40, 0, 0, 0xc0]), [16384, -16384]);
    assert_eq!(half(1, 32, &0x4000_0000i32.to_le_bytes()), [16384]);
    assert_eq!(half(3, 32, &(-0.5f32).to_le_bytes()), [-16384]);
    // Louder than the file can hold is cut to fit.
    assert_eq!(half(3, 32, &2.0f32.to_le_bytes()), [32767]);
    assert_eq!(half(1, 16, &100i16.to_le_bytes()), [100]);
}

#[test]
fn an_import_of_many_channels_is_mixed_to_one_and_a_strange_file_says_why() {
    let data: Vec<u8> = [300i16, 0, 0].iter().flat_map(|s| s.to_le_bytes()).collect();
    let wave = Wave::import(&file(1, 16, 3, &data)).unwrap();
    assert_eq!((wave.channels, wave.rate, wave.pcm), (1, 8_000, vec![100]));
    assert!(Wave::import(&file(2, 4, 1, &[1, 2])).unwrap_err().contains("format 2"));
    assert!(Wave::import(b"not a sound").is_err());
    // The build's own reader stays strict.
    assert!(Wave::from_audio(&file(1, 24, 1, &[0, 0, 0x40])).is_err());
}
