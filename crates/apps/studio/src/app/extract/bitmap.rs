//! A `bitm` as a PNG per image (the base mip), named by sequence and
//! frame, a DDS of every decoded mip when asked, and `<stem>.bitmap.json`:
//! each image's size, format, kind, sequence and files. Decoded by the
//! bitmap tab's decoder (`tags::DecodedTag::read`, `assets::decode_image`).
//!
//! | Image                         | Files                                      |
//! |-------------------------------|--------------------------------------------|
//! | the only one                  | `<stem>.png`                               |
//! | frame `f` of sequence `s`     | `<stem>.s<s>.f<f>.png`                     |
//! | in no sequence                | `<stem>.i<image>.png`                      |
//! | a cube map, faces             | `….px.png` `….nx.png` … `….nz.png`         |
//! | a cube map, cross             | `….cross.png` (4 x 3 faces, +Z in front)   |
//! | a volume                      | `….z<slice>.png`                           |
//! | with DDS                      | `….dds` beside, uncompressed BGRA8         |
use std::path::{Path, PathBuf};

use serde_json::json;
use tags::{TagData, TextureKind};

use super::{Cube, Item, Options, Out, with_suffix};
use crate::app::App;

/// Cube faces in the decoder's order (+X, -X, +Y, -Y, +Z, -Z).
const FACES: [&str; 6] = ["px", "nx", "py", "ny", "pz", "nz"];

/// Where each face goes in the cross, in face units: `-Y`/`+Y` above and
/// below `+Z`, then `-X`, `+Z`, `+X`, `-Z` across the middle row.
const CROSS: [(u32, u32); 6] = [(2, 1), (0, 1), (1, 0), (1, 2), (1, 1), (3, 1)];

/// The bitmap's images and sequences, read from the tag.
struct Layout {
    bitmap: tags::Bitmap,
}

impl Layout {
    fn read(app: &App, item: &Item) -> Result<Self, String> {
        let mut map = app.open_shown_map()?;
        let decoded = tags::DecodedTag::read(&mut map, item.tag).map_err(|e| e.to_string())?;
        let TagData::Bitmap(bitmap) = decoded.data else {
            return Err(format!("{} is not a bitmap", item.name));
        };
        Ok(Self { bitmap: *bitmap })
    }

    /// Image `i`'s stem: by sequence and frame, by index, or the bitmap's.
    fn stem(&self, base: &Path, i: usize) -> PathBuf {
        if self.bitmap.images.len() == 1 {
            return base.to_path_buf();
        }
        for (s, seq) in self.bitmap.sequences.iter().enumerate() {
            let first = seq.wire.first_image.max(0) as usize;
            let n = usize::from(seq.wire.image_count);
            if (first..first + n).contains(&i) {
                return with_suffix(base, &format!(".s{s}.f{}", i - first));
            }
        }
        with_suffix(base, &format!(".i{i}"))
    }

    /// The sequence and frame image `i` is in, if any.
    fn frame(&self, i: usize) -> Option<(usize, String, usize)> {
        self.bitmap.sequences.iter().enumerate().find_map(|(s, seq)| {
            let first = seq.wire.first_image.max(0) as usize;
            let n = usize::from(seq.wire.image_count);
            (first..first + n).contains(&i).then(|| (s, label(&seq.wire.label[..]), i - first))
        })
    }

    /// The PNGs image `i` writes.
    fn pngs(&self, base: &Path, i: usize, o: &Options) -> Vec<PathBuf> {
        let img = &self.bitmap.images[i];
        let stem = self.stem(base, i);
        match img.kind {
            TextureKind::Cube => match o.cube {
                Cube::Faces => FACES.iter().map(|f| with_suffix(&stem, &format!(".{f}.png"))).collect(),
                Cube::Cross => vec![with_suffix(&stem, ".cross.png")],
            },
            TextureKind::D3 if img.dimensions[2] > 1 => {
                (0..img.dimensions[2]).map(|z| with_suffix(&stem, &format!(".z{z}.png"))).collect()
            }
            _ => vec![with_suffix(&stem, ".png")],
        }
    }
}

/// A sequence's label: the bytes up to the first NUL.
fn label(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn kind_name(kind: TextureKind) -> &'static str {
    match kind {
        TextureKind::D2 => "2d",
        TextureKind::D3 => "3d",
        TextureKind::Cube => "cube",
        TextureKind::Unknown(_) => "unknown",
    }
}

pub(super) fn plan(app: &mut App, item: &Item, base: &Path, o: &Options) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    let layout = Layout::read(app, item)?;
    let mut files = Vec::new();
    for i in 0..layout.bitmap.images.len() {
        files.extend(layout.pngs(base, i, o));
        if o.dds {
            files.push(with_suffix(&layout.stem(base, i), ".dds"));
        }
    }
    files.push(with_suffix(base, ".bitmap.json"));
    let notes = if layout.bitmap.images.is_empty() { vec!["the bitmap has no images".into()] } else { Vec::new() };
    Ok((files, notes))
}

pub(super) fn write(app: &mut App, item: &Item, base: &Path, o: &Options) -> Result<Vec<Out>, String> {
    let layout = Layout::read(app, item)?;
    let mut files = app.shown_raw_files()?;
    let mut out = Vec::new();
    let mut rows = Vec::new();
    let mut failed = 0;
    for (i, img) in layout.bitmap.images.iter().enumerate() {
        let pngs = layout.pngs(base, i, o);
        let frame = layout.frame(i);
        let mut row = json!({
            "image": i,
            "width": img.dimensions[0], "height": img.dimensions[1], "depth": img.dimensions[2],
            "format": format!("{:?}", img.format), "kind": kind_name(img.kind), "mips": img.mip_count,
            "sequence": frame.as_ref().map(|f| f.0), "sequence_label": frame.as_ref().map(|f| f.1.clone()),
            "frame": frame.as_ref().map(|f| f.2),
        });
        let decoded = match assets::decode_image(img, &mut files) {
            Ok(d) => d,
            Err(e) => {
                failed += 1;
                out.push(Out::Note(format!("image {i}: {e}")));
                row["error"] = json!(e.to_string());
                rows.push(row);
                continue;
            }
        };
        let base_levels: Vec<&assets::Level> = decoded.levels.iter().filter(|l| l.level == 0).collect();
        let pictures = pictures(img.kind, o.cube, &base_levels)?;
        let mut names = Vec::new();
        for (path, (w, h, rgba)) in pngs.iter().zip(pictures) {
            let png = bitmap_edit::encode_png(w, h, &rgba).map_err(|e| e.to_string())?;
            names.push(file_name(path));
            out.push(Out::File(path.clone(), png));
        }
        if o.dds {
            let path = with_suffix(&layout.stem(base, i), ".dds");
            names.push(file_name(&path));
            out.push(Out::File(path, dds(img.kind, &decoded.levels)));
        }
        if decoded.lod != 0 {
            out.push(Out::Note(format!("image {i}: only mip {} on of the image is stored in this map", decoded.lod)));
        }
        row["files"] = json!(names);
        rows.push(row);
    }
    if failed > 0 && failed == layout.bitmap.images.len() {
        return Err(format!("none of the {failed} images decoded"));
    }
    let sequences: Vec<_> = layout
        .bitmap
        .sequences
        .iter()
        .map(|s| json!({ "label": label(&s.wire.label[..]), "first_image": s.wire.first_image, "image_count": s.wire.image_count }))
        .collect();
    let sidecar = json!({ "tag": item.id, "images": rows, "sequences": sequences });
    let text = serde_json::to_vec_pretty(&sidecar).map_err(|e| e.to_string())?;
    out.push(Out::File(with_suffix(base, ".bitmap.json"), text));
    Ok(out)
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The pictures of an image's base level, in [`Layout::pngs`]'s order:
/// six faces or one cross for a cube, a slice each for a volume, else one.
fn pictures(kind: TextureKind, cube: Cube, levels: &[&assets::Level]) -> Result<Vec<(u32, u32, Vec<u8>)>, String> {
    let first = levels.first().ok_or("the image has no base level")?;
    let (w, h) = (first.width, first.height);
    let plane = w as usize * h as usize * 4;
    match kind {
        TextureKind::Cube => {
            let mut faces: Vec<&[u8]> = Vec::new();
            for f in 0..6u32 {
                let l = levels.iter().find(|l| l.face == f).ok_or_else(|| format!("cube face {f} is missing"))?;
                faces.push(l.rgba.get(..plane).ok_or("a cube face is short")?);
            }
            match cube {
                Cube::Faces => Ok(faces.iter().map(|f| (w, h, f.to_vec())).collect()),
                Cube::Cross => Ok(vec![cross(w, h, &faces)]),
            }
        }
        TextureKind::D3 if first.depth > 1 => (0..first.depth as usize)
            .map(|z| {
                let px = first.rgba.get(z * plane..(z + 1) * plane).ok_or("a depth slice is short")?;
                Ok((w, h, px.to_vec()))
            })
            .collect(),
        _ => Ok(vec![(w, h, first.rgba.get(..plane).ok_or("the base level is short")?.to_vec())]),
    }
}

/// Six `w` x `h` faces laid out as a horizontal cross (4 x 3 faces);
/// the empty cells are transparent.
pub(crate) fn cross(w: u32, h: u32, faces: &[&[u8]]) -> (u32, u32, Vec<u8>) {
    let (cw, ch) = (w * 4, h * 3);
    let mut px = vec![0u8; cw as usize * ch as usize * 4];
    for (face, &(cx, cy)) in faces.iter().zip(CROSS.iter()) {
        for y in 0..h {
            let src = (y * w * 4) as usize;
            let dst = (((cy * h + y) * cw + cx * w) * 4) as usize;
            px[dst..dst + w as usize * 4].copy_from_slice(&face[src..src + w as usize * 4]);
        }
    }
    (cw, ch, px)
}

/// An uncompressed DDS (32-bit BGRA) of every decoded level, face-major
/// then by mip as the decoder gives them, the order DDS stores cube maps
/// in; a volume's level holds all its slices.
pub(crate) fn dds(kind: TextureKind, levels: &[assets::Level]) -> Vec<u8> {
    const CAPS: u32 = 0x1;
    const HEIGHT: u32 = 0x2;
    const WIDTH: u32 = 0x4;
    const PITCH: u32 = 0x8;
    const PIXELFORMAT: u32 = 0x1000;
    const MIPMAPCOUNT: u32 = 0x2_0000;
    const DEPTH: u32 = 0x80_0000;
    let Some(first) = levels.first() else { return Vec::new() };
    let mips = levels.iter().filter(|l| l.face == first.face).count() as u32;
    let cube = matches!(kind, TextureKind::Cube);
    let volume = matches!(kind, TextureKind::D3) && first.depth > 1;
    let mut flags = CAPS | HEIGHT | WIDTH | PITCH | PIXELFORMAT;
    if mips > 1 {
        flags |= MIPMAPCOUNT;
    }
    if volume {
        flags |= DEPTH;
    }
    let mut caps = 0x1000u32; // TEXTURE
    if mips > 1 || cube || volume {
        caps |= 0x8; // COMPLEX
    }
    if mips > 1 {
        caps |= 0x40_0000; // MIPMAP
    }
    let caps2 = if cube { 0x200 | 0xFC00 } else if volume { 0x20_0000 } else { 0 };
    let mut b = Vec::new();
    let u = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
    b.extend_from_slice(b"DDS ");
    u(&mut b, 124);
    u(&mut b, flags);
    u(&mut b, first.height);
    u(&mut b, first.width);
    u(&mut b, first.width * 4);
    u(&mut b, if volume { first.depth } else { 0 });
    u(&mut b, mips);
    for _ in 0..11 {
        u(&mut b, 0);
    }
    // DDS_PIXELFORMAT: RGB | ALPHAPIXELS, 32 bits, BGRA masks.
    u(&mut b, 32);
    u(&mut b, 0x40 | 0x1);
    u(&mut b, 0);
    u(&mut b, 32);
    u(&mut b, 0x00ff_0000);
    u(&mut b, 0x0000_ff00);
    u(&mut b, 0x0000_00ff);
    u(&mut b, 0xff00_0000);
    u(&mut b, caps);
    u(&mut b, caps2);
    for _ in 0..3 {
        u(&mut b, 0);
    }
    for l in levels {
        for px in l.rgba.chunks_exact(4) {
            b.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    b
}
