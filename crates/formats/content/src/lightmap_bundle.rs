//! The lightmap bundle (`.h2lm`) of our own bake: the pages one BSP's lighting
//! is drawn from (docs/rewrites/native-render/lighting/gpu-lightmaps.md,
//! "The layout" and "Install").
//!
//! File: the magic [`MAGIC`], the version (u32 LE), the manifest's byte
//! length (u32 LE), the manifest as TOML, then every layer blob in the order
//! the manifest lists them. Each blob's SHA-256 is in the manifest and is
//! checked on [`Bundle::read`].
//!
//! Layers, per page and mip: `ambient` (`Rgb9e5Ufloat`, 4 bytes a texel),
//! `red`, `green`, `blue` (`Rgba8Snorm`, a channel's linear SH) and one
//! `sun n` (`Rgba8Snorm`) for each sky light in the manifest. Texels are
//! row-major; mip `m` of a page is `max(1, size >> m)` on each side.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Sha256, relight::sun_directory};

/// The first four bytes of a bundle.
pub const MAGIC: [u8; 4] = *b"H2LM";
/// The layout this code writes and reads.
pub const VERSION: u32 = 1;
/// The directory under the data root that holds the bundles.
pub const DIRECTORY: &str = "lightmaps";
/// A bundle's file extension.
pub const EXTENSION: &str = "h2lm";

const HEADER: usize = 12;
const MAX_MANIFEST: usize = 1 << 24;
const MAX_MIPS: usize = 16;

/// `<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm`. The map's name is
/// reduced as [`sun_directory`] does, so no name leaves the directory.
pub fn path_for(data_root: &Path, map: &str, bsp: u16, state_hash: &Sha256) -> PathBuf {
    data_root
        .join(DIRECTORY)
        .join(sun_directory(map, bsp))
        .join(format!("{state_hash}.{EXTENSION}"))
}

/// A sky light the bake split out into its own layer.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sun {
    /// The sky's index in the BSP.
    pub sky: u32,
    /// The light's index in that sky.
    pub light: u32,
    /// World-space unit vector from a receiver towards the sun.
    pub direction: [f32; 3],
}

/// A page's size at mip 0 and its mip count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageShape {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub mips: u32,
}

/// One layer blob's name, byte length and digest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerDigest {
    pub name: String,
    pub bytes: u64,
    pub digest: Sha256,
}

/// The text at the head of a bundle. [`Bundle::write`] fills `version`,
/// `pages` and `layers` from the pages, so a caller sets the rest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub map: String,
    pub map_checksum: u32,
    pub structure_checksum: u32,
    pub bsp: u16,
    /// The BSP's state (gpu-lightmaps.md, "Install"); the file's name.
    pub state_hash: Sha256,
    /// The bake's tier, as the recipe names it.
    pub tier: String,
    /// Page size against the retail bitmap: 1, 2 or 4.
    pub scale: u8,
    pub suns: Vec<Sun>,
    pub pages: Vec<PageShape>,
    pub layers: Vec<LayerDigest>,
}

impl Manifest {
    /// A manifest with no pages yet.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        map: &str,
        map_checksum: u32,
        structure_checksum: u32,
        bsp: u16,
        state_hash: Sha256,
        tier: &str,
        scale: u8,
        suns: Vec<Sun>,
    ) -> Self {
        Self {
            version: VERSION,
            map: map.to_owned(),
            map_checksum,
            structure_checksum,
            bsp,
            state_hash,
            tier: tier.to_owned(),
            scale,
            suns,
            pages: Vec::new(),
            layers: Vec::new(),
        }
    }
}

/// One mip of a page, texel by texel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Level {
    /// `rgb9e5` irradiance ([`rgb9e5_pack`]).
    pub ambient: Vec<u32>,
    /// Red, green and blue linear SH in the tangent frame ([`snorm8_pack`]).
    pub sh: [Vec<[i8; 4]>; 3],
    /// One per manifest sun: `xyz` the direction in the tangent frame, `w`
    /// the baked visibility.
    pub suns: Vec<Vec<[i8; 4]>>,
}

/// One lightmap page with its mips, largest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub mips: Vec<Level>,
}

/// A whole bundle.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundle {
    pub manifest: Manifest,
    pub pages: Vec<Page>,
}

/// Why a bundle was not written or read.
#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    #[error("lightmap bundle {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("not a lightmap bundle (wrong magic)")]
    BadMagic,
    #[error("lightmap bundle version {found}, this build reads {}", VERSION)]
    BadVersion { found: u32 },
    #[error("lightmap bundle layer {layer} fails its digest")]
    BadDigest { layer: String },
    #[error("lightmap bundle size: {0}")]
    BadSize(String),
    #[error("lightmap bundle manifest: {0}")]
    BadManifest(String),
}

fn mip_dim(size: u32, mip: usize) -> u32 {
    (size >> mip.min(31)).max(1)
}

fn texels(page: &PageShape, mip: usize) -> u64 {
    u64::from(mip_dim(page.width, mip)) * u64::from(mip_dim(page.height, mip))
}

/// The layers a manifest's pages and suns imply: name and byte length, in
/// file order.
fn expected_layers(m: &Manifest) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    for p in &m.pages {
        for mip in 0..p.mips as usize {
            let n = texels(p, mip) * 4;
            let base = format!("p{}.m{mip}", p.index);
            out.push((format!("{base}.ambient"), n));
            for c in ["red", "green", "blue"] {
                out.push((format!("{base}.{c}"), n));
            }
            for s in 0..m.suns.len() {
                out.push((format!("{base}.sun{s}"), n));
            }
        }
    }
    out
}

fn check_shape(m: &Manifest) -> Result<(), BundleError> {
    if !matches!(m.scale, 1 | 2 | 4) {
        return Err(BundleError::BadSize(format!(
            "scale {} is not 1, 2 or 4",
            m.scale
        )));
    }
    for p in &m.pages {
        if p.width == 0 || p.height == 0 || p.mips == 0 || p.mips as usize > MAX_MIPS {
            return Err(BundleError::BadSize(format!(
                "page {} is {}x{} with {} mips",
                p.index, p.width, p.height, p.mips
            )));
        }
    }
    Ok(())
}

fn push_texels(out: &mut Vec<u8>, v: &[[i8; 4]]) {
    for t in v {
        out.extend(t.map(|b| b as u8));
    }
}

fn unpack_texels(b: &[u8]) -> Vec<[i8; 4]> {
    b.chunks_exact(4)
        .map(|c| [c[0] as i8, c[1] as i8, c[2] as i8, c[3] as i8])
        .collect()
}

impl Bundle {
    /// The file's bytes. The manifest's `version`, `pages` and `layers` are
    /// set from the pages; a layer of the wrong size is refused.
    pub fn to_bytes(&self) -> Result<Vec<u8>, BundleError> {
        let mut m = self.manifest.clone();
        m.version = VERSION;
        m.pages = self
            .pages
            .iter()
            .map(|p| PageShape {
                index: p.index,
                width: p.width,
                height: p.height,
                mips: p.mips.len() as u32,
            })
            .collect();
        check_shape(&m)?;
        let want = expected_layers(&m);
        let mut blobs: Vec<Vec<u8>> = Vec::with_capacity(want.len());
        for p in &self.pages {
            for l in &p.mips {
                if l.suns.len() != m.suns.len() {
                    return Err(BundleError::BadSize(format!(
                        "page {} has {} sun layers, the manifest {} suns",
                        p.index,
                        l.suns.len(),
                        m.suns.len()
                    )));
                }
                let mut b = Vec::with_capacity(l.ambient.len() * 4);
                for x in &l.ambient {
                    b.extend_from_slice(&x.to_le_bytes());
                }
                blobs.push(b);
                for c in l.sh.iter().chain(&l.suns) {
                    let mut b = Vec::with_capacity(c.len() * 4);
                    push_texels(&mut b, c);
                    blobs.push(b);
                }
            }
        }
        m.layers = Vec::with_capacity(want.len());
        for ((name, bytes), blob) in want.into_iter().zip(&blobs) {
            if blob.len() as u64 != bytes {
                return Err(BundleError::BadSize(format!(
                    "layer {name} is {} bytes, its page implies {bytes}",
                    blob.len()
                )));
            }
            m.layers.push(LayerDigest {
                name,
                bytes,
                digest: Sha256::of(blob),
            });
        }
        let text = toml::to_string(&m).map_err(|e| BundleError::BadManifest(e.to_string()))?;
        let body: usize = blobs.iter().map(Vec::len).sum();
        let mut out = Vec::with_capacity(HEADER + text.len() + body);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
        for b in &blobs {
            out.extend_from_slice(b);
        }
        Ok(out)
    }

    /// Parses and verifies a file's bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, BundleError> {
        if bytes.len() < HEADER || bytes[..4] != MAGIC {
            return Err(BundleError::BadMagic);
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if version != VERSION {
            return Err(BundleError::BadVersion { found: version });
        }
        let mlen = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        if mlen > MAX_MANIFEST || HEADER + mlen > bytes.len() {
            return Err(BundleError::BadSize(format!("manifest of {mlen} bytes")));
        }
        let text = std::str::from_utf8(&bytes[HEADER..HEADER + mlen])
            .map_err(|e| BundleError::BadManifest(e.to_string()))?;
        let manifest: Manifest =
            toml::from_str(text).map_err(|e| BundleError::BadManifest(e.to_string()))?;
        if manifest.version != version {
            return Err(BundleError::BadVersion {
                found: manifest.version,
            });
        }
        check_shape(&manifest)?;
        let want = expected_layers(&manifest);
        let listed_ok = manifest.layers.len() == want.len()
            && manifest
                .layers
                .iter()
                .zip(&want)
                .all(|(l, (n, b))| &l.name == n && l.bytes == *b);
        if !listed_ok {
            return Err(BundleError::BadSize(
                "layer list does not match the pages".into(),
            ));
        }
        let total: u64 = want.iter().map(|(_, b)| b).sum();
        let body = &bytes[HEADER + mlen..];
        if body.len() as u64 != total {
            return Err(BundleError::BadSize(format!(
                "{} bytes of layers, the manifest lists {total}",
                body.len()
            )));
        }
        let mut blobs = Vec::with_capacity(want.len());
        let mut at = 0usize;
        for l in &manifest.layers {
            let blob = &body[at..at + l.bytes as usize];
            at += blob.len();
            if Sha256::of(blob) != l.digest {
                return Err(BundleError::BadDigest {
                    layer: l.name.clone(),
                });
            }
            blobs.push(blob);
        }
        let mut blobs = blobs.into_iter();
        let mut pages = Vec::with_capacity(manifest.pages.len());
        for shape in &manifest.pages {
            let mut mips = Vec::with_capacity(shape.mips as usize);
            for _ in 0..shape.mips {
                let ambient = blobs
                    .next()
                    .expect("layer list length was checked")
                    .chunks_exact(4)
                    .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                    .collect();
                let mut sh: [Vec<[i8; 4]>; 3] = Default::default();
                for c in &mut sh {
                    *c = unpack_texels(blobs.next().expect("layer list length was checked"));
                }
                let suns = (0..manifest.suns.len())
                    .map(|_| unpack_texels(blobs.next().expect("layer list length was checked")))
                    .collect();
                mips.push(Level { ambient, sh, suns });
            }
            pages.push(Page {
                index: shape.index,
                width: shape.width,
                height: shape.height,
                mips,
            });
        }
        Ok(Self { manifest, pages })
    }

    /// Writes the bundle, making the directory and replacing the file whole.
    pub fn write(&self, path: &Path) -> Result<(), BundleError> {
        let bytes = self.to_bytes()?;
        let io = |source| BundleError::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(io)?;
        }
        let tmp = path.with_extension("h2lm.tmp");
        fs::write(&tmp, bytes).map_err(io)?;
        fs::rename(&tmp, path).map_err(io)
    }

    /// Reads and verifies a bundle.
    pub fn read(path: &Path) -> Result<Self, BundleError> {
        let bytes = fs::read(path).map_err(|source| BundleError::Io {
            path: path.to_owned(),
            source,
        })?;
        Self::from_bytes(&bytes)
    }
}

const E5_BIAS: i32 = 15;
const E5_MANT: i32 = 9;
const E5_MAX_EXP: i32 = 31;
/// The largest value `rgb9e5` holds: `(511 / 512) * 2^16`.
pub const RGB9E5_MAX: f32 = 65408.0;

/// Packs linear RGB into a shared-exponent 9/9/9/5 word (red in the low
/// bits). Negative and NaN components become 0 and large ones clamp to
/// [`RGB9E5_MAX`]. Rounds to nearest.
pub fn rgb9e5_pack(rgb: [f32; 3]) -> u32 {
    let c = rgb.map(|v| {
        if v.is_nan() {
            0.0
        } else {
            v.clamp(0.0, RGB9E5_MAX)
        }
    });
    let max = c[0].max(c[1]).max(c[2]);
    // floor(log2(max)) from the float's exponent; anything under 2^-16 is
    // raised to the smallest exponent the format has
    let log2 = if max > 0.0 {
        ((max.to_bits() >> 23) & 0xff) as i32 - 127
    } else {
        i32::MIN
    };
    let denom = |e: i32| 2f32.powi(e - E5_BIAS - E5_MANT);
    let mut exp = log2.max(-E5_BIAS - 1) + 1 + E5_BIAS;
    if ((max / denom(exp)) + 0.5).floor() as i32 == 1 << E5_MANT {
        exp += 1;
    }
    let exp = exp.clamp(0, E5_MAX_EXP);
    let d = denom(exp);
    let m = c.map(|v| (((v / d) + 0.5).floor() as u32).min(511));
    m[0] | m[1] << 9 | m[2] << 18 | (exp as u32) << 27
}

/// The linear RGB an `rgb9e5` word holds.
pub fn rgb9e5_unpack(w: u32) -> [f32; 3] {
    let d = 2f32.powi((w >> 27) as i32 - E5_BIAS - E5_MANT);
    [w & 511, (w >> 9) & 511, (w >> 18) & 511].map(|m| m as f32 * d)
}

/// A value in -1..=1 as `Rgba8Snorm` stores it: the nearest of 127 steps;
/// out of range clamps and NaN is 0.
pub fn snorm8_pack(v: f32) -> i8 {
    if v.is_nan() {
        0
    } else {
        (v.clamp(-1.0, 1.0) * 127.0).round() as i8
    }
}

/// The value an `Rgba8Snorm` byte holds (-128 reads as -1, as the GPU does).
pub fn snorm8_unpack(b: i8) -> f32 {
    (f32::from(b) / 127.0).max(-1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Rng;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2lm-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn rgb9e5_round_trips_within_precision() {
        assert_eq!(rgb9e5_unpack(rgb9e5_pack([0.0; 3])), [0.0; 3]);
        let mut rng = Rng::new(7);
        for _ in 0..2000 {
            let scale = 2f32.powi(rng.below(30) as i32 - 14);
            let v = [0, 1, 2].map(|_| (rng.next() >> 40) as f32 / (1u64 << 24) as f32 * scale);
            let max = v[0].max(v[1]).max(v[2]);
            let back = rgb9e5_unpack(rgb9e5_pack(v));
            for i in 0..3 {
                // half a step of the shared exponent: 2^-9 of the largest
                let tol = max * 2f32.powi(-8) + 2f32.powi(-25);
                assert!((back[i] - v[i]).abs() <= tol, "{v:?} {back:?}");
            }
        }
    }

    #[test]
    fn rgb9e5_edges() {
        // below the smallest step goes to 0; the step itself holds
        assert_eq!(rgb9e5_unpack(rgb9e5_pack([1e-9; 3])), [0.0; 3]);
        let step = 2f32.powi(-24);
        assert_eq!(
            rgb9e5_unpack(rgb9e5_pack([step, 0.0, 0.0])),
            [step, 0.0, 0.0]
        );
        // powers of two are exact across the range
        for e in -14..=15 {
            let v = 2f32.powi(e);
            assert_eq!(rgb9e5_unpack(rgb9e5_pack([v, v, v])), [v; 3], "2^{e}");
        }
        // large values clamp, as do infinity, negatives and NaN
        assert_eq!(
            rgb9e5_unpack(rgb9e5_pack([1e9, f32::INFINITY, 65408.0])),
            [RGB9E5_MAX; 3]
        );
        assert_eq!(
            rgb9e5_unpack(rgb9e5_pack([-1.0, f32::NAN, 1.0])),
            [0.0, 0.0, 1.0]
        );
        // a mantissa that rounds up carries into the exponent
        let near = 2.0 - 2f32.powi(-12);
        assert_eq!(rgb9e5_unpack(rgb9e5_pack([near, 0.0, 0.0]))[0], 2.0);
    }

    #[test]
    fn snorm8_round_trips() {
        for b in -127..=127i8 {
            assert_eq!(snorm8_pack(snorm8_unpack(b)), b);
        }
        assert_eq!(snorm8_unpack(-128), -1.0);
        assert_eq!(snorm8_pack(2.0), 127);
        assert_eq!(snorm8_pack(-2.0), -127);
        assert_eq!(snorm8_pack(f32::NAN), 0);
        assert_eq!(snorm8_pack(0.0), 0);
        let mut rng = Rng::new(3);
        for _ in 0..1000 {
            let v = (rng.below(2001) as f32 - 1000.0) / 1000.0;
            assert!((snorm8_unpack(snorm8_pack(v)) - v).abs() <= 0.5 / 127.0 + 1e-6);
        }
    }

    fn sample() -> Bundle {
        let mut rng = Rng::new(11);
        let suns = vec![
            Sun {
                sky: 0,
                light: 0,
                direction: [0.0, 0.6, 0.8],
            },
            Sun {
                sky: 0,
                light: 1,
                direction: [1.0, 0.0, 0.0],
            },
        ];
        let manifest = Manifest::new(
            "bloodgulch",
            0xdead_beef,
            0x1234_5678,
            1,
            Sha256::of(b"state"),
            "high",
            2,
            suns,
        );
        let tex = |rng: &mut Rng, n: usize| -> Vec<[i8; 4]> {
            (0..n)
                .map(|_| [0, 1, 2, 3].map(|_| rng.next() as i8))
                .collect()
        };
        let mut pages = Vec::new();
        for (index, w, h) in [(0u32, 4u32, 2u32), (3, 3, 3)] {
            let mut mips = Vec::new();
            for m in 0..2 {
                let n = (mip_dim(w, m) * mip_dim(h, m)) as usize;
                let ambient = (0..n)
                    .map(|_| rgb9e5_pack([rng.below(100) as f32 / 7.0; 3]))
                    .collect();
                mips.push(Level {
                    ambient,
                    sh: [tex(&mut rng, n), tex(&mut rng, n), tex(&mut rng, n)],
                    suns: vec![tex(&mut rng, n), tex(&mut rng, n)],
                });
            }
            pages.push(Page {
                index,
                width: w,
                height: h,
                mips,
            });
        }
        Bundle { manifest, pages }
    }

    #[test]
    fn bundle_round_trips_through_a_file() {
        let dir = tmp("round");
        let b = sample();
        let path = path_for(&dir, "blood gulch", 1, &b.manifest.state_hash);
        assert!(path.ends_with(format!(
            "lightmaps/blood_gulch-bsp1/{}.h2lm",
            b.manifest.state_hash
        )));
        b.write(&path).unwrap();
        let back = Bundle::read(&path).unwrap();
        assert_eq!(back.pages, b.pages);
        assert_eq!(back.manifest.suns, b.manifest.suns);
        assert_eq!(back.manifest.state_hash, b.manifest.state_hash);
        assert_eq!(back.manifest.layers.len(), 2 * 2 * (4 + 2));
        assert_eq!(back.manifest.pages.len(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_flipped_byte_is_refused_by_its_digest() {
        let bytes = sample().to_bytes().unwrap();
        let mlen = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let mut bad = bytes.clone();
        bad[HEADER + mlen + 5] ^= 1;
        assert!(matches!(
            Bundle::from_bytes(&bad),
            Err(BundleError::BadDigest { layer }) if layer == "p0.m0.ambient"
        ));
        // a flip in the last layer is caught too
        let mut bad = bytes;
        *bad.last_mut().unwrap() ^= 0x80;
        assert!(matches!(
            Bundle::from_bytes(&bad),
            Err(BundleError::BadDigest { .. })
        ));
    }

    #[test]
    fn wrong_magic_version_and_size_are_named() {
        let bytes = sample().to_bytes().unwrap();
        let mut bad = bytes.clone();
        bad[0] = b'X';
        assert!(matches!(
            Bundle::from_bytes(&bad),
            Err(BundleError::BadMagic)
        ));
        let mut bad = bytes.clone();
        bad[4..8].copy_from_slice(&(VERSION + 1).to_le_bytes());
        assert!(matches!(
            Bundle::from_bytes(&bad),
            Err(BundleError::BadVersion { found }) if found == VERSION + 1
        ));
        assert!(matches!(
            Bundle::from_bytes(&bytes[..bytes.len() - 1]),
            Err(BundleError::BadSize(_))
        ));
        let mut long = bytes;
        long.push(0);
        assert!(matches!(
            Bundle::from_bytes(&long),
            Err(BundleError::BadSize(_))
        ));
        let mut b = sample();
        b.pages[0].mips[0].ambient.pop();
        assert!(matches!(b.to_bytes(), Err(BundleError::BadSize(_))));
        let mut b = sample();
        b.manifest.scale = 3;
        assert!(matches!(b.to_bytes(), Err(BundleError::BadSize(_))));
    }
}
