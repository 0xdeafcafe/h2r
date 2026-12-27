//! How a picture of a package is kept in the game: its format and its
//! smaller copies (docs/apps/studio/design/picture.md, "How it is kept").
//!
//! A `bitmap` item's `inputs` say what is not usual about it:
//!
//! * `<stem>.stored.toml` is a [`Stored`]. With none the picture is kept as
//!   [`Stored::usual`] has it: compressed and with every smaller copy where
//!   its sides allow, but interface art whole and at one size.
//! * `<stem>.copy<n>.png` is smaller copy `n`, painted by hand: the picture
//!   halved `n` times. The others are made from the picture.
//!
//! [`shape`] is what the game is given, before a pixel is encoded.
use std::fmt::Write as _;

use assets::bitmap::texture_desc;
use assets::encode::{LOD_ALIGN, Planes};
use assets::write::{Reshape, reshaped, suggest_format};
use serde::Deserialize;
use tags::{Image, PixelFormat};

use crate::bitmap::Picture;
use crate::bitmap_images::{IMAGE_LEN, image_of};
use crate::picture_output::{format_name, format_named};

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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    version: u32,
    format: String,
    copies: bool,
}

/// Whether the bitmap at `path` is the interface's: drawn a pixel for a
/// pixel, and never far away.
pub fn is_interface(path: &str) -> bool {
    let path = path.to_ascii_lowercase().replace('/', "\\");
    path.starts_with("ui\\")
        || path.contains("\\ui\\")
        || path.contains("hud")
        || path.contains("font")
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
    };

    /// How the picture at `path` is kept when nobody says.
    pub fn usual(path: &str, size: [u32; 2]) -> Stored {
        if is_interface(path) || !is_even(size) {
            Stored::WHOLE
        } else {
            Stored {
                format: None,
                copies: true,
            }
        }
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
/// format when `stored` has none.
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
        .unwrap_or_else(|| suggest_format(planes, PixelFormat::Dxt1));
    let [width, height] = size;
    let (image, changes) = reshaped(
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

/// `picture` as [`shape`] asks for it.
pub(crate) fn with_planes<T>(picture: &Picture, f: impl FnOnce(&Planes) -> T) -> T {
    f(&Planes {
        width: u32::from(picture.width),
        height: u32::from(picture.height),
        depth: 1,
        planes: &[&picture.rgba],
    })
}

#[cfg(test)]
#[path = "stored_picture_tests.rs"]
mod tests;
