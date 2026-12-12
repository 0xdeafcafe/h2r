use super::*;

#[test]
fn a_card_covers_the_picture_cropping_the_overflow() {
    // 4x2 onto 2x2: scale 1 by height, the middle two columns.
    let rgba: Vec<u8> = (0..8u8).flat_map(|i| [i * 10, 0, 0, 255]).collect();
    let out = cover(4, 2, &rgba, 2, 2);
    let reds: Vec<u8> = out.chunks(4).map(|p| p[0]).collect();
    assert_eq!(reds, [10, 20, 50, 60]);
    // The same size: unchanged.
    assert_eq!(cover(4, 2, &rgba, 4, 2), rgba);
    // Halo 1's 139x113 onto retail's 220x207: every pixel written.
    let big = cover(139, 113, &vec![200; 139 * 113 * 4], 220, 207);
    assert_eq!(big.len(), 220 * 207 * 4);
    assert!(big.iter().all(|&b| b == 200));
}
