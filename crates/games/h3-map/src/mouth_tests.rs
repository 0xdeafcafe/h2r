//! Mouths of invented lines.

use super::*;

struct Mem(Vec<u8>);

impl TagMemory for Mem {
    fn read_addr(&mut self, addr: u32, len: usize) -> Result<Vec<u8>> {
        let at = addr as usize;
        let bytes = self.0.get(at..at + len).map(<[u8]>::to_vec);
        bytes.ok_or_else(|| Error::Invalid(format!("{addr:#x} is past the invented memory")))
    }
}

impl Mem {
    fn words(&mut self, at: usize, words: &[u32]) {
        for (i, w) in words.iter().enumerate() {
            self.0[at + 4 * i..at + 4 * i + 4].copy_from_slice(&w.to_be_bytes());
        }
    }

    fn key(&mut self, at: usize, ms: i16, phonemes: [u8; 3], weights: [u8; 3]) {
        self.0[at..at + 2].copy_from_slice(&ms.to_be_bytes());
        self.0[at + 2..at + 5].copy_from_slice(&phonemes);
        self.0[at + 5..at + 8].copy_from_slice(&weights);
    }
}

const DATA: u32 = 0x40;
const TAKES: u32 = 0x60;
const FACES: u32 = 0xa0;
const SEQUENCE: u32 = 0xc0;
const KEYS: u32 = 0x100;

/// Two takes: one of four ticks with a face of three keys, and one of two
/// ticks with a curve alone.
fn memory() -> Mem {
    let mut m = Mem(vec![0; 0x140]);
    m.words(0, &[6, 0, 0, DATA, 0, 2, TAKES, 0, 2, FACES, 0]);
    m.0[DATA as usize..][..6].copy_from_slice(&[0, 255, 51, 0, 102, 204]);
    m.words(TAKES as usize, &[0, 4, 0, 0, 4, 2, 0, 0]);
    m.words(FACES as usize, &[1, SEQUENCE, 0, 0, 0, 0]);
    let times = [-0.25f32, 1.0, 0.125, 0.25].map(f32::to_bits);
    m.words(SEQUENCE as usize, &times);
    m.words(SEQUENCE as usize + 0x1c, &[3, KEYS, 0]);
    m.key(KEYS as usize, -250, [0, 1, 2], [0, 0, 0]);
    m.key(KEYS as usize + 8, 0, [4, 9, 0], [127, 0, 0]);
    m.key(KEYS as usize + 16, 500, [9, 4, 0], [127, 64, 0]);
    m
}

#[test]
fn each_take_has_its_own_curve_and_face() {
    let mouths = read(&mut memory(), 0).unwrap();
    let [first, second] = &mouths[..] else { panic!("two takes") };
    assert_eq!(first.curve, [0, 255, 51, 0]);
    assert_eq!(second, &Mouth { curve: vec![102, 204], face: None });
    let face = first.face.as_ref().unwrap();
    assert_eq!((face.span, face.fade), ([-0.25, 1.0], [0.125, 0.25]));
    assert_eq!(face.keys.len(), 3);
    assert_eq!(face.keys[2], Key { ms: 500, phonemes: [9, 4, 0], weights: [127, 64, 0] });
    assert_eq!((first.ends(), second.ends()), (1.0, 2.0 / HZ));
}

#[test]
fn a_mouth_outside_its_data_or_of_no_known_shape_is_refused() {
    let mut short = memory();
    short.words(0, &[5]);
    assert!(matches!(read(&mut short, 0), Err(Error::Bounds { what: "mouth curve", .. })));
    let mut odd = memory();
    odd.key(KEYS as usize, 0, [16, 0, 0], [0, 0, 0]);
    assert!(read(&mut odd, 0).is_err());
    let mut many = memory();
    many.words(0x14, &[u32::MAX]);
    assert!(read(&mut many, 0).is_err());
}

#[test]
fn a_face_goes_from_shape_to_shape_and_fades_at_its_ends() {
    let face = read(&mut memory(), 0).unwrap().remove(0).face.unwrap();
    let at = |seconds: f32| {
        let shapes = face.shapes(seconds);
        (shapes[4], shapes[9])
    };
    assert_eq!(at(-9.0), (0.0, 0.0));
    assert_eq!(at(0.0), (1.0, 0.0));
    let (four, nine) = at(0.25);
    assert!((four - (1.0 + 64.0 / 127.0) / 2.0).abs() < 1e-5 && (nine - 0.5).abs() < 1e-5, "{four} {nine}");
    assert!(at(0.05).1 < 0.1, "it leaves a key slowly");
    assert_eq!(at(9.0), (64.0 / 127.0, 1.0));
    assert_eq!([-0.5, -0.25, 0.5, 1.5].map(|s| face.speaks(s)), [0.0, 0.0, 1.0, 0.0]);
    assert!((face.speaks(0.875) - 0.5).abs() < 1e-5);
}

#[test]
fn the_jaw_is_open_by_the_tick_it_is_at() {
    let mouth = read(&mut memory(), 0).unwrap().remove(0);
    assert_eq!([-0.1, 0.01, 0.04, 0.07, 1.0].map(|s| mouth.open(s)), [0.0, 0.0, 1.0, 0.2, 0.0]);
}

#[test]
fn a_line_with_a_curve_alone_opens_the_widest_shape_by_it() {
    let mut mouths = read(&mut memory(), 0).unwrap();
    let (cry, line) = (mouths.remove(1), mouths.remove(0));
    assert_eq!(line.shapes(), line.face);
    let face = cry.shapes().unwrap();
    assert_eq!(face.keys.iter().map(|k| k.ms).collect::<Vec<_>>(), [0, 33]);
    assert!((face.shapes(0.0)[4] - 0.4).abs() < 0.01 && (face.shapes(1.0)[4] - 0.8).abs() < 0.01);
    assert_eq!(Mouth::default().shapes(), None);
}
