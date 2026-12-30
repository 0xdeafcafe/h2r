//! How a picture of a package is kept in the game: its format and its
//! smaller copies (docs/apps/studio/design/picture.md, "How it is kept").
//!
//! A `bitmap` item's `inputs` say what is not usual about it:
//!
//! * `<stem>.stored.toml` is a [`Stored`]. With none the picture is kept as
//!   [`Stored::usual`] has it: compressed and with every smaller copy where
//!   its sides allow, but interface art whole and at one size, and bumps as
//!   numbers into the game's list of directions. The picture itself has
//!   whole directions, whichever way they are kept: a build makes the
//!   numbers of them, where it has the list ([`crate::bumps`]).
//! * `<stem>.copy<n>.png` is smaller copy `n`, painted by hand: the picture
//!   halved `n` times. The others are made from the picture.
//!
//! [`shape`] is what the game is given, before a pixel is encoded.
//! [`kept_as`] says what it takes, and [`keep`] writes what is beside it.
use std::fmt::Write as _;
use std::path::Path;

use assets::bitmap::texture_desc;
use assets::encode::{LOD_ALIGN, Planes};
use assets::write::{Reshape, compressed, made_as, reshaped, suggest_format};
use content::package::{Kind, MANIFEST_FILE, Manifest};
use hostfs::PathExt;
use serde::Deserialize;
use tags::{Image, PixelFormat};

use crate::bitmap::Picture;
use crate::bitmap_images::{IMAGE_LEN, image_of};
use crate::bumps::Table;
use crate::importer::ImportRefusal;
use crate::picture_output::{format_name, format_named};
use crate::rename::Plan;

/// What the settings' file name ends in.
pub const SUFFIX: &str = ".stored.toml";
/// The settings' version.
const VERSION: u32 = 1;
/// The format that is chosen by the picture.
const AUTO: &str = "auto";

/// Image flags: the texture cache loads the pixels, and rows one after
/// another.
const CACHED: u16 = 0x200;
const LINEAR: u16 = 0x10;

/// How a picture is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stored {
    /// Its format; `None` is the smallest that holds what the picture has.
    pub format: Option<PixelFormat>,
    /// Whether it has smaller copies, for far away.
    pub copies: bool,
    /// An exact number of smaller copies, when the picture matches a slot.
    pub mip_count: Option<u16>,
    /// The bitmap header's image usage, when the slot supplies one.
    pub usage: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    version: u32,
    format: String,
    copies: bool,
    mip_count: Option<u16>,
    usage: Option<u16>,
}

/// Whether the bitmap at `path` is the interface's: drawn a pixel for a
/// pixel, and never far away. The folder of the package that made it says nothing
/// of it.
pub fn is_interface(path: &str) -> bool {
    let path = content::package::short_path(path).to_ascii_lowercase().replace('/', "\\");
    path.starts_with("ui\\")
        || path.contains("\\ui\\")
        || path.contains("hud")
        || path.contains("font")
}

/// Whether the bitmap at `path` is of bumps, each pixel a direction, by what
/// it is called.
pub fn is_bumps(path: &str) -> bool {
    let last = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let last = last.to_ascii_lowercase();
    last.contains("bump") || last.contains("_bmp") || last.contains("normal")
}

/// Whether a picture `w` by `h` can have smaller copies and be compressed.
pub fn is_even([w, h]: [u32; 2]) -> bool {
    w.is_power_of_two() && h.is_power_of_two()
}

impl Stored {
    /// Whole, and at one size.
    pub const WHOLE: Stored = Stored {
        format: Some(PixelFormat::Argb8888),
        copies: false,
        mip_count: None,
        usage: None,
    };

    /// How the picture at `path` is kept when nobody says.
    pub fn usual(path: &str, size: [u32; 2]) -> Stored {
        if is_interface(path) || !is_even(size) {
            Stored::WHOLE
        } else {
            Stored {
                format: is_bumps(path).then_some(PixelFormat::P8Bump),
                copies: true,
                ..Self::WHOLE
            }
        }
    }

    /// Why a picture of `size` cannot be kept so.
    pub fn suits(self, size: [u32; 2]) -> Result<(), String> {
        let packed = self.format.is_some_and(compressed);
        let numbers = self.format == Some(PixelFormat::P8Bump);
        if is_even(size) || !(packed || numbers || self.copies) {
            return Ok(());
        }
        let what = if packed {
            "cannot be compressed"
        } else if numbers {
            "cannot have its bumps from the game's list"
        } else {
            "cannot have smaller copies"
        };
        Err(format!(
            "{} by {} {what}: its sides have to be 4, 8, 16 and on, or it is kept whole",
            size[0], size[1]
        ))
    }

    pub fn parse(text: &str) -> Result<Stored, String> {
        let read: Read = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        if read.version != VERSION {
            return Err(format!(
                "version {}: this build reads {VERSION}",
                read.version
            ));
        }
        let format = match read.format.as_str() {
            AUTO => None,
            name => Some(
                format_named(name)
                    .ok_or_else(|| format!("format {name:?} is not one a picture is written in"))?,
            ),
        };
        Ok(Stored {
            format,
            copies: read.copies,
            mip_count: read.mip_count,
            usage: read.usage,
        })
    }

    pub fn to_toml(self) -> String {
        let mut out = String::new();
        let format = self.format.and_then(format_name).unwrap_or(AUTO);
        let _ = write!(
            out,
            "version = {VERSION}\nformat = \"{format}\"\ncopies = {}\n",
            self.copies
        );
        if let Some(count) = self.mip_count {
            let _ = writeln!(out, "mip_count = {count}");
        }
        if let Some(usage) = self.usage {
            let _ = writeln!(out, "usage = {usage}");
        }
        out
    }
}

/// The settings beside the item's source `source`.
pub fn settings_file(source: &str) -> String {
    format!("{}{SUFFIX}", stem(source))
}

/// Copy `copy` of the picture at `source`, painted by hand.
pub fn copy_file(source: &str, copy: u32) -> String {
    format!("{}.copy{copy}.png", stem(source))
}

fn stem(source: &str) -> &str {
    source.strip_suffix(".png").unwrap_or(source)
}

/// Which smaller copy `file` is, when it is one.
pub fn copy_of(file: &str) -> Option<u32> {
    let (_, n) = file.strip_suffix(".png")?.rsplit_once(".copy")?;
    n.parse().ok().filter(|n| (1..32).contains(n))
}

/// What a new bitmap of a picture `size` is, kept as `stored`: the image,
/// and its record but for where the pixels are. `planes` are asked for the
/// format when `stored` has none, and whether there is a list of directions
/// for bumps.
pub fn shape(size: [u32; 2], stored: Stored, planes: &Planes) -> Result<(Image, Vec<u8>), String> {
    let mut record = vec![0u8; IMAGE_LEN];
    record[..4].copy_from_slice(&map::FourCC(*b"bitm").as_u32().to_le_bytes());
    record[8] = 1;
    // A picture with no smaller copies keeps its rows one after another; one
    // with them says so before it has a size.
    let flags = if stored.copies {
        CACHED
    } else {
        CACHED | LINEAR
    };
    record[0xe..0x10].copy_from_slice(&flags.to_le_bytes());
    record[0x14] = u8::from(stored.copies);
    let (blank, _) = image_of(&record)?;
    let format = stored
        .format
        .map(|f| made_as(f, size, planes.palette.is_some()))
        .unwrap_or_else(|| suggest_format(planes, PixelFormat::Dxt1));
    let [width, height] = size;
    let (mut image, changes) = reshaped(
        &blank,
        Reshape {
            width,
            height,
            format,
        },
    )
    .map_err(|e| e.to_string())?;
    for (at, bytes) in changes {
        let at = at as usize;
        record[at..at + bytes.len()].copy_from_slice(&bytes);
    }
    if let Some(count) = stored.mip_count {
        image.mip_count = image.mip_count.min(count);
        image.wire.mip_count = image.mip_count;
        record[0x14..0x16].copy_from_slice(&image.mip_count.to_le_bytes());
    }
    for (at, side) in [(0x10, width), (0x12, height)] {
        record[at..at + 2].copy_from_slice(&((side / 2) as u16).to_le_bytes());
    }
    Ok((image, record))
}

/// The bytes `image` takes, its smaller copies with it.
pub fn bytes_of(image: &Image) -> Result<u64, String> {
    let layout = texture_desc(image, 0)
        .and_then(|d| Ok(d.layout()?))
        .map_err(|e| e.to_string())?;
    Ok(layout.total_size.next_multiple_of(LOD_ALIGN) as u64)
}

/// What a picture is in the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    pub format: PixelFormat,
    /// Its smaller copies.
    pub copies: u32,
    /// What all of it takes.
    pub bytes: u64,
}

/// What a new bitmap of the picture `rgba` is, kept as `stored`, where the
/// game's list of directions is `table`. With a format in `stored` no pixel
/// is looked at, and `rgba` may be empty.
pub fn kept_as(
    size: [u32; 2],
    stored: Stored,
    rgba: &[u8],
    table: Option<&Table>,
) -> Result<Kept, String> {
    stored.suits(size)?;
    let planes = Planes {
        width: size[0],
        height: size[1],
        depth: 1,
        planes: &[rgba],
        palette: table,
    };
    let (image, _) = shape(size, stored, &planes)?;
    Ok(Kept {
        format: image.format,
        copies: u32::from(image.mip_count),
        bytes: bytes_of(&image)?,
    })
}

/// The files that go with a picture's own.
#[derive(Clone, Debug, Default)]
pub struct Files {
    pub write: Vec<(String, Vec<u8>)>,
    /// Those of them that the game is built from beside the picture.
    pub inputs: Vec<String>,
    /// The ones that are no longer.
    pub gone: Vec<String>,
}

/// Writes `files` for the picture that item `index` of the package at `dir`
/// adds, and has the item name the ones it is built from. All of it is done
/// or none of it is.
pub fn keep(dir: &Path, index: usize, files: Files) -> Result<(), ImportRefusal> {
    use ImportRefusal::{Failed, Refused};
    let path = dir.join(MANIFEST_FILE);
    let failed = |e: std::io::Error| Failed(format!("{}: {e}", path.display()));
    let text = hostfs::read_to_string(&path).map_err(failed)?;
    let mut manifest = Manifest::from_toml(&text).map_err(|e| Failed(e.to_string()))?;
    let item = manifest
        .items
        .get_mut(index)
        .filter(|i| i.kind == Kind::Bitmap && crate::added_tag(i).is_some())
        .ok_or_else(|| Refused(format!("item {index} is no picture of the package's own")))?;
    let mut plan = Plan {
        write: files.write,
        gone: files.gone,
    };
    if item.inputs != files.inputs {
        item.inputs = files.inputs;
        manifest.validate().map_err(|e| Refused(e.to_string()))?;
        let now = manifest.to_toml_over(&text).map_err(|e| Failed(e.to_string()))?;
        plan.write.push((MANIFEST_FILE.to_owned(), now.into_bytes()));
    }
    let written = |file: &String| plan.write.iter().any(|(f, _)| f == file);
    plan.gone = plan
        .gone
        .iter()
        .filter(|f| !written(f) && dir.join(f).fs_exists())
        .cloned()
        .collect();
    plan.run(dir)
}

/// `picture` as [`shape`] asks for it.
pub(crate) fn with_planes<T>(
    picture: &Picture,
    table: Option<&Table>,
    f: impl FnOnce(&Planes) -> T,
) -> T {
    f(&Planes {
        width: u32::from(picture.width),
        height: u32::from(picture.height),
        depth: 1,
        planes: &[&picture.rgba],
        palette: table,
    })
}

#[cfg(test)]
#[path = "stored_picture_tests.rs"]
mod tests;
