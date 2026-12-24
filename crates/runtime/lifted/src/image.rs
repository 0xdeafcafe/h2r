//! The user's retail XBE, for the tests that check ports against it.
//!
//! `H2_XBE`, or `disc/default.xbe` in the checkout, pinned by hash.
//! Nothing from it is copied into the repository: tests read it at run
//! time and skip without it.

use std::path::PathBuf;
use std::sync::OnceLock;

use ir::interp::FlatMemory;

use crate::code::Original;

/// The retail XBE the contracts were recovered from.
pub const IMAGE_SHA256: &str = "03215919bb7163259257d361f4c7bf802a7ab12aa85e2689436369b5c427935d";

/// `H2_XBE`, or `disc/default.xbe` in the checkout, if it exists.
pub fn xbe_path() -> Option<PathBuf> {
    let p = std::env::var_os("H2_XBE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/default.xbe")
        });
    p.is_file().then_some(p)
}

/// The image, parsed and analysed once per test binary.
pub struct Image {
    pub bytes: &'static [u8],
    pub xbe: &'static xbe::Xbe<'static>,
    pub analysis: &'static analyze::Analysis,
    /// The sections loaded at their addresses from zero, as the harness
    /// loads them (`lift::harness::load_image`).
    pub ram: FlatMemory,
}

impl Image {
    /// The image, or `None` (with a note on stderr) when there is none.
    /// `H2_XBE` naming no readable file, or an image with another hash,
    /// panics: the caller asked for something that is not there.
    pub fn get() -> Option<&'static Image> {
        Self::get_with(|xbe| analyze::analyze(xbe).unwrap())
    }

    /// Like `get`, with a caller-provided cache for raw discovery. The
    /// image is verified before discovery and shared within this process.
    /// The loader must return the unmodified result of `analyze::analyze`.
    pub fn get_with(discover: impl FnOnce(&xbe::Xbe<'_>) -> analyze::Analysis) -> Option<&'static Image> {
        static IMAGE: OnceLock<Option<Image>> = OnceLock::new();
        IMAGE
            .get_or_init(|| {
                let Some(path) = xbe_path() else {
                    assert!(
                        std::env::var_os("H2_XBE").is_none(),
                        "H2_XBE does not name a readable file"
                    );
                    eprintln!("SKIPPED: tests against the lifted original need H2_XBE");
                    return None;
                };
                let bytes: &'static [u8] =
                    Box::leak(std::fs::read(&path).unwrap().into_boxed_slice());
                assert_eq!(
                    sha256(bytes),
                    IMAGE_SHA256,
                    "{} is not the base image",
                    path.display()
                );
                let xbe: &'static xbe::Xbe<'static> =
                    Box::leak(Box::new(xbe::Xbe::parse(bytes).unwrap()));
                let analysis = Box::leak(Box::new(discover(xbe)));
                let ram = lift::harness::load_image(xbe).unwrap();
                Some(Image {
                    bytes,
                    xbe,
                    analysis,
                    ram,
                })
            })
            .as_ref()
    }

    /// [`get`](Self::get), for tests that cannot run without it.
    pub fn require() -> &'static Image {
        Self::get().expect("set H2_XBE to the private base image for this oracle")
    }

    /// A copy of the loaded image with a bounded scratch region for a
    /// differential test. The harness allocates a full console's RAM. Only
    /// the XBE headers and mapped sections must precede the test's data.
    pub fn fixture_ram(&self, scratch: std::ops::Range<u32>) -> FlatMemory {
        assert_eq!(self.ram.base, 0);
        let end = self.xbe.base.checked_add(self.xbe.size_of_image).expect("image extent");
        assert!(end <= scratch.start, "scratch overlaps image ending at {end:#x}");
        assert!(scratch.start < scratch.end, "empty scratch region");
        FlatMemory {
            base: 0,
            bytes: self.ram.bytes[..scratch.end as usize].to_vec(),
        }
    }

    /// A fresh lifted original over this image (its own instruction cache).
    pub fn original(&self) -> Original {
        Original::new(self.analysis, self.xbe).expect("the base image lifts")
    }
}

/// Plain SHA-256 (FIPS 180-4) as hex, only to pin the image.
pub fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// SplitMix64: the seeded generator the differential fixtures draw from.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn u32(&mut self) -> u32 {
        self.next_u64() as u32
    }
    pub fn below(&mut self, n: u32) -> u32 {
        self.u32() % n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_answers() {
        assert_eq!(
            sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
