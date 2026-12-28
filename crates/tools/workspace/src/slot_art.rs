//! One owned PNG into one existing material slot (docs/tools/workspace/tag-workspace.md,
//! "Art into a material slot").
//!
//! A shader's bitmap slot (`postprocess[0].bitmaps[i]`) names a retail
//! bitmap and the image of it to draw. The art goes in as a package of two
//! items that reuse what exists:
//!
//! | Item | Does |
//! |---|---|
//! | `bitmap-images` | appends the PNG to the slot's bitmap, shaped like the image the slot draws now ([`crate::bitmap_images`]: the fit, every mip) |
//! | `edits` | sets the slot's `image` to the new image, with `from` the image it drew, so it is for that retail content only |
//!
//! Nothing else of the bitmap or the shader changes: another shader that
//! draws the bitmap's retail images draws them still.
//!
//! [`pick`] is the slot picker: it takes the facts of one slot and either
//! gives the [`SlotTarget`] or refuses by name ([`SlotRefusal`]).
//! [`facts_from_set`] reads the facts from a map's tags; Studio reads them
//! from the open map. [`into_package`] writes the items. [`preview`] draws
//! the slot before and after at a mip, from the same fit the build uses.
use hostfs::PathExt;
use std::path::Path;

use bitmap_edit::resample;
use content::package::{Item, Kind, LOCK_FILE, MANIFEST_FILE, Manifest, Maps};
use map::FourCC;
use map::build::{FixupKind, TagPayload, TagSet};
use serde::Serialize;
use tags::defs::{Defs, Target, Val, from_built};
use tags::{Image, PixelFormat, TextureKind};

use crate::bitmap::{Picture, decode};
use crate::edit::{SetLine, TagEdit, edits_text};
use crate::fit::{Alpha, fit, writable};
use crate::importer::{ImportRefusal, file_stem};

const SHAD: FourCC = FourCC(*b"shad");
const BITM: FourCC = FourCC(*b"bitm");
/// The images block of a bitmap, and a record's size.
const IMAGES: u32 = 0x44;

/// The field of a bitmap slot the art's image index is written to.
pub fn image_path(slot: usize) -> String {
    format!("postprocess[0].bitmaps[{slot}].image")
}

/// What the picker needs to know about a slot, however it was read.
#[derive(Clone, Debug)]
pub struct SlotFacts {
    /// The shader's path (`shaders\default`).
    pub shader: String,
    /// The slot asked for.
    pub slot: usize,
    /// How many bitmap slots the shader has.
    pub slots: usize,
    /// The bitmap the slot names, with its images; `None` for a slot that
    /// names none (the rasteriser's default draws).
    pub bitmap: Option<BitmapFacts>,
    /// The slot's `image` field as it is.
    pub image: i32,
}

/// A bitmap as the picker reads it.
#[derive(Clone, Debug)]
pub struct BitmapFacts {
    pub path: String,
    /// Each image's record, as the map has it.
    pub images: Vec<Image>,
}

/// Why a slot is not one art goes into, by what is at fault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotRefusal {
    NoSuchSlot {
        shader: String,
        slot: usize,
        slots: usize,
    },
    NullSlot {
        shader: String,
        slot: usize,
    },
    NoImages {
        bitmap: String,
    },
    NotFlat {
        bitmap: String,
        image: u32,
        kind: String,
    },
    Format {
        bitmap: String,
        image: u32,
        format: PixelFormat,
    },
    LowerMipOnly {
        bitmap: String,
        image: u32,
    },
}

impl std::fmt::Display for SlotRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSuchSlot {
                shader,
                slot,
                slots,
            } => write!(
                f,
                "{shader} has {slots} bitmap slots: there is no slot {slot}"
            ),
            Self::NullSlot { shader, slot } => write!(
                f,
                "slot {slot} of {shader} names no bitmap, so there is no image to shape the art like"
            ),
            Self::NoImages { bitmap } => write!(f, "bitmap {bitmap} has no images"),
            Self::NotFlat {
                bitmap,
                image,
                kind,
            } => write!(
                f,
                "image {image} of {bitmap} is a {kind} image: art goes into a 2D one"
            ),
            Self::Format {
                bitmap,
                image,
                format,
            } => write!(
                f,
                "image {image} of {bitmap} is {format:?}, not a picture format Studio writes"
            ),
            Self::LowerMipOnly { bitmap, image } => write!(
                f,
                "image {image} of {bitmap} stores only a lower mip in this map (its pixels are in a shared map)"
            ),
        }
    }
}

impl std::error::Error for SlotRefusal {}

/// A slot the art can go into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotTarget {
    pub shader: String,
    pub slot: usize,
    pub bitmap: String,
    /// The image the slot draws now, wrapped by the image count as the
    /// engine does: the art is shaped like it.
    pub like: u32,
    /// The slot's `image` field as it is (what the edit's `from` checks).
    pub was: i32,
    /// The index the art will have: the bitmap's retail image count.
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    /// Mips below the first the image stores.
    pub mips: u16,
}

/// The slot picker: `facts` as a [`SlotTarget`], or the refusal.
pub fn pick(facts: &SlotFacts) -> Result<SlotTarget, SlotRefusal> {
    let SlotFacts {
        shader,
        slot,
        slots,
        ..
    } = facts;
    if slot >= slots {
        return Err(SlotRefusal::NoSuchSlot {
            shader: shader.clone(),
            slot: *slot,
            slots: *slots,
        });
    }
    let Some(bitmap) = &facts.bitmap else {
        return Err(SlotRefusal::NullSlot {
            shader: shader.clone(),
            slot: *slot,
        });
    };
    let count = bitmap.images.len();
    if count == 0 {
        return Err(SlotRefusal::NoImages {
            bitmap: bitmap.path.clone(),
        });
    }
    let like = facts.image.rem_euclid(count as i32) as usize;
    let shape = &bitmap.images[like];
    let at = like as u32;
    if shape.kind != TextureKind::D2 {
        return Err(SlotRefusal::NotFlat {
            bitmap: bitmap.path.clone(),
            image: at,
            kind: format!("{:?}", shape.kind),
        });
    }
    if !writable(shape.format) {
        return Err(SlotRefusal::Format {
            bitmap: bitmap.path.clone(),
            image: at,
            format: shape.format,
        });
    }
    if shape.wire.lod_sizes[0] == 0 {
        return Err(SlotRefusal::LowerMipOnly {
            bitmap: bitmap.path.clone(),
            image: at,
        });
    }
    Ok(SlotTarget {
        shader: shader.clone(),
        slot: *slot,
        bitmap: bitmap.path.clone(),
        like: at,
        was: facts.image,
        index: count as u32,
        width: u32::from(shape.dimensions[0]),
        height: u32::from(shape.dimensions[1]),
        format: shape.format,
        mips: shape.mip_count,
    })
}

/// The facts of slot `slot` of shader `shader` in `set`: read from the
/// built tags, so the picker is the same on a test map as on the base.
pub fn facts_from_set(set: &TagSet, shader: &str, slot: usize) -> Result<SlotFacts, String> {
    let id = set
        .find(SHAD, shader)
        .ok_or_else(|| format!("the map has no shader {shader}"))?;
    let TagPayload::Built(block) = &set.tag(id).ok_or("the shader is gone")?.payload else {
        return Err(format!("shader {shader} is not a built tag"));
    };
    let def = Defs::builtin().group(SHAD).ok_or("no definition of shad")?;
    let rec = from_built(def, block).map_err(|e| format!("reading shader {shader}: {e}"))?;
    let Some(Val::Block(bitmaps)) = rec.at("postprocess[0].bitmaps") else {
        return Err(format!("shader {shader} has no compiled postprocess"));
    };
    let slots = bitmaps.len();
    let (bitmap, image) = match bitmaps.get(slot) {
        None => (None, 0),
        Some(b) => {
            let image = match b.get("image") {
                Some(Val::Int(i)) => *i as i32,
                _ => 0,
            };
            let bitmap = match b.get("bitmap") {
                Some(Val::Ref {
                    target: Target::Id(t),
                    ..
                })
                | Some(Val::Datum(Target::Id(t))) => Some(*t),
                _ => None,
            };
            (bitmap, image)
        }
    };
    let bitmap = bitmap
        .map(|t| -> Result<BitmapFacts, String> {
            let path = set
                .slots
                .get(t.index())
                .and_then(|s| s.name.clone())
                .ok_or_else(|| "the slot's bitmap has no name".to_owned())?;
            let entry = set
                .tag(t)
                .ok_or_else(|| format!("the map has no bitmap {path}"))?;
            if entry.group != BITM {
                return Err(format!("{path} is not a bitmap"));
            }
            let TagPayload::Built(root) = &entry.payload else {
                return Err(format!("bitmap {path} is not a built tag"));
            };
            Ok(BitmapFacts {
                images: images_of(root, &path)?,
                path,
            })
        })
        .transpose()?;
    Ok(SlotFacts {
        shader: shader.to_owned(),
        slot,
        slots,
        bitmap,
        image,
    })
}

/// Each image record of a built bitmap.
fn images_of(root: &map::build::Block, path: &str) -> Result<Vec<Image>, String> {
    let child = root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { child, .. } if f.offset == IMAGES => Some(child),
            _ => None,
        })
        .ok_or_else(|| format!("bitmap {path} has no images block"))?;
    child
        .bytes
        .chunks_exact(crate::bitmap_images::IMAGE_LEN)
        .map(|r| crate::bitmap_images::image_of(r).map(|(i, _)| i))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("bitmap {path}: {e}"))
}

/// What [`into_package`] wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Written {
    /// The art, in the package.
    pub art: String,
    /// The edit file, in the package.
    pub edits: String,
    /// The `bitmap-images` item and the `edits` item.
    pub items: [usize; 2],
}

/// Write the art into the local package at `dir`: the PNG under `art/`,
/// the edit under `edits/`, both items in the manifest and the lock
/// following the files. `png` is checked first (a PNG Studio decodes) and
/// nothing stays written on a refusal after the first file. The package
/// may not add images to `target`'s bitmap already: the index the edit
/// names counts from the retail images.
pub fn into_package(
    dir: &Path,
    package: &str,
    target: &SlotTarget,
    id: &str,
    png: &[u8],
    maps: Maps,
) -> Result<Written, ImportRefusal> {
    use ImportRefusal::{Failed, Params, Refused};
    decode(png).map_err(|e| Refused(format!("the art: {e}")))?;
    let id = file_stem(id, "art");
    let manifest_path = dir.join(MANIFEST_FILE);
    let text = hostfs::read_to_string(&manifest_path)
        .map_err(|e| Failed(format!("{}: {e}", manifest_path.display())))?;
    let mut manifest = Manifest::from_toml(&text)
        .map_err(|e| Failed(format!("{}: {e}", manifest_path.display())))?;
    if manifest
        .items
        .iter()
        .any(|i| i.kind == Kind::BitmapImages && i.tag.as_deref() == Some(target.bitmap.as_str()))
    {
        return Err(Refused(format!(
            "package {package:?} adds images to {} already: its indices count from the retail images",
            target.bitmap
        )));
    }
    let art = format!("art/{id}.png");
    let edits = format!("edits/{id}.yaml");
    for rel in [&art, &edits] {
        if dir.join(rel).fs_exists() {
            return Err(Refused(format!("{} exists", dir.join(rel).display())));
        }
    }
    let line = SetLine {
        path: image_path(target.slot),
        from: Some(serde_yaml_ng::Value::from(i64::from(target.was))),
        value: serde_yaml_ng::Value::from(i64::from(target.index)),
    };
    let edit = TagEdit {
        tag: format!("shad:{}", target.shader),
        was: None,
        block: Vec::new(),
        set: vec![line],
    };
    let edit_text = edits_text(&[edit]).map_err(Params)?;
    let mut written: Vec<std::path::PathBuf> = Vec::new();
    let undo = |written: &[std::path::PathBuf], e: String| {
        for f in written {
            let _ = hostfs::remove_file(f);
        }
        Failed(e)
    };
    for (rel, bytes) in [(&art, png), (&edits, edit_text.as_bytes())] {
        let path = dir.join(rel);
        let put = path
            .parent()
            .map_or(Ok(()), hostfs::create_dir_all)
            .and_then(|()| hostfs::write(&path, bytes));
        if let Err(e) = put {
            return Err(undo(&written, format!("{}: {e}", path.display())));
        }
        written.push(path);
    }
    let first = manifest.items.len();
    manifest.items.push(Item {
        kind: Kind::BitmapImages,
        inputs: vec![art.clone()],
        source: None,
        tag: Some(target.bitmap.clone()),
        maps: maps.clone(),
        replaces: None,
        was: None,
        like: Some(target.like),
        preset: None,
    });
    manifest.items.push(Item {
        kind: Kind::Edits,
        inputs: Vec::new(),
        source: Some(edits.clone()),
        tag: None,
        maps,
        replaces: None,
        was: None,
        like: None,
        preset: None,
    });
    manifest
        .validate()
        .map_err(|e| undo(&written, e.to_string()))?;
    let now = manifest.to_toml_over(&text).map_err(|e| undo(&written, e.to_string()))?;
    hostfs::write(&manifest_path, now)
        .map_err(|e| undo(&written, format!("{}: {e}", manifest_path.display())))?;
    let loaded = crate::Loaded::from_dir(dir).map_err(|e| Failed(e.to_string()))?;
    hostfs::write(dir.join(LOCK_FILE), loaded.package.lock.to_toml())
        .map_err(|e| Failed(format!("{LOCK_FILE}: {e}")))?;
    Ok(Written {
        art,
        edits,
        items: [first, first + 1],
    })
}

/// The slot drawn before and after, at one mip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotPreview {
    /// The mip drawn: 0 is the image's own size, each more halves it.
    pub mip: u32,
    pub before: Picture,
    pub after: Picture,
}

/// The mip a slot drawn `on_screen` pixels wide samples: the largest whose
/// width is still at least `on_screen`, within the image's mips. A slot
/// that is a HUD picture draws at its own size, mip 0.
pub fn mip_for(target: &SlotTarget, on_screen: u32) -> u32 {
    let mut mip = 0;
    while mip < u32::from(target.mips)
        && (target.width >> (mip + 1)).max(1) >= on_screen.max(1)
        && (target.width >> (mip + 1)) >= 1
    {
        mip += 1;
    }
    mip
}

fn at_mip(rgba: &[u8], w: u32, h: u32, mip: u32) -> Result<Picture, String> {
    let (dw, dh) = ((w >> mip).max(1), (h >> mip).max(1));
    let rgba = resample(rgba, w, h, dw, dh).map_err(|e| e.to_string())?;
    Ok(Picture {
        width: u16::try_from(dw).map_err(|_| "the image is too wide")?,
        height: u16::try_from(dh).map_err(|_| "the image is too high")?,
        rgba,
    })
}

/// `before`, the slot's image at its own size, and the art, both at `mip`.
/// The art is fitted as the build fits it, so `after` is what the game
/// draws once the package is built. Mips are made by the Textures tool's
/// own resample.
pub fn preview(
    target: &SlotTarget,
    before: &Picture,
    png: &[u8],
    mip: u32,
) -> Result<SlotPreview, String> {
    if mip > u32::from(target.mips) {
        return Err(format!(
            "mip {mip}: the image stores {} below its first",
            target.mips
        ));
    }
    if u32::from(before.width) != target.width || u32::from(before.height) != target.height {
        return Err(format!(
            "the before picture is {}x{}, the slot {}x{}",
            before.width, before.height, target.width, target.height
        ));
    }
    let art = decode(png).map_err(|e| format!("the art: {e}"))?;
    let fitted = fit(
        &art.rgba,
        u32::from(art.width),
        u32::from(art.height),
        target.width,
        target.height,
        Some(target.format),
        Alpha::Auto,
    )?;
    Ok(SlotPreview {
        mip,
        before: at_mip(&before.rgba, target.width, target.height, mip)?,
        after: at_mip(&fitted.rgba, target.width, target.height, mip)?,
    })
}

/// The PNG of a picture.
pub fn png_of(pic: &Picture) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, u32::from(pic.width), u32::from(pic.height));
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&pic.rgba).map_err(|e| e.to_string())?;
        w.finish().map_err(|e| e.to_string())?;
    }
    Ok(out)
}

#[cfg(test)]
#[path = "slot_art_tests.rs"]
mod tests;
