//! The reference draft and the finished pictures it asks of the image jobs.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Traits;

pub const MAX_REFERENCES: usize = 10;

/// One picture request yields four choices, independent of the number of
/// texture maps in a material. The local test source follows this layout too.
pub(crate) const ALTERNATIVE_SHEET: &str =
    "Draw a sheet of four distinct alternatives in two equal columns and two equal rows. \
     Each cell is a complete picture. No gutters, borders, captions or labels. \
     Keep the same framing and texture coordinates in each cell. \
     Vary the finish and detail, keeping all four faithful to the request.";

pub(crate) type UseStamp = (Target, u64, u64, u64);

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Bitmap {
        bitmap: String,
        #[serde(default)]
        image: usize,
        #[serde(default)]
        package: Option<String>,
    },
    Material {
        material: String,
    },
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    #[default]
    Style,
    Shape,
    Colours,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Self::Style => "Style",
            Self::Shape => "Shape",
            Self::Colours => "Colours",
        }
    }
}

/// Origin is assigned at Studio's read or import boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Origin {
    Disc,
    Own,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Media {
    Picture,
    /// The points of the edges a person joins, and those near them
    /// (docs/apps/studio/whole-levels.md, "Join").
    JoinPoints,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Send {
    Words,
    Api,
    WindowMake,
    /// Make in the Join window.
    WindowJoin,
}

/// The upload rule. A disc mark takes precedence over a file's stated
/// origin. Only a person's Make can send a protected picture, and only the
/// one in the Join window the points of what is joined there.
pub(crate) fn access(
    origin: Origin,
    bytes: &[u8],
    media: Media,
    send: Send,
) -> Result<bool, &'static str> {
    let protected = origin != Origin::Own || content::disc_mark::holds(bytes);
    match (media, protected, send) {
        (Media::Picture, _, Send::Words) => Ok(false),
        (_, false, _)
        | (Media::Picture, true, Send::WindowMake | Send::WindowJoin)
        | (Media::JoinPoints, true, Send::WindowJoin) => Ok(true),
        (Media::Picture, true, Send::Api) => {
            Err("ai.disc_upload: Press Make in Studio to send this picture")
        }
        (Media::JoinPoints, true, _) => {
            Err("ai.disc_upload: Press Make in the Join window to send these points")
        }
        (Media::Other, true, _) => Err("ai.disc_upload: This file stays on this computer"),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub name: String,
    pub role: Role,
    /// Studio's copy for the thumbnail. Disc copies carry the disc mark.
    pub path: PathBuf,
    pub words_only: bool,
    pub send_pixels: bool,
    /// Only a pick in the window can authorise protected pixels on Make.
    /// A draft prepared by a tool still requires the person to pick them.
    pub picked: bool,
    pub(crate) traits: Traits,
    pub(crate) bytes: Arc<[u8]>,
    pub(crate) origin: Origin,
    pub(crate) format: Option<tags::PixelFormat>,
    pub(crate) target: Option<Target>,
}

#[derive(Clone, Debug, Default)]
pub struct Draft {
    /// Window-local identity for undoing edits to one draft's references.
    pub serial: u64,
    pub(crate) control: Option<crate::control_input::Destination>,
    pub target: Option<Target>,
    pub update: bool,
    pub references: Vec<Reference>,
    pub notes: String,
    pub size: Option<(u32, u32)>,
    pub rect: Option<[u32; 4]>,
    pub tag: String,
    pub package: String,
    pub map_only: bool,
    pub run: Option<u64>,
    pub provider: Option<&'static str>,
    pub flat: bool,
    pub before: bool,
    pub ready: bool,
    /// Local UV coverage for the part picked on the model.
    pub part: Option<usize>,
    pub mask: Option<Arc<[u8]>>,
    pub(crate) world: u64,
    pub(crate) original: Option<Reference>,
}

#[derive(Clone, Debug)]
pub struct Output {
    pub role: String,
    pub path: PathBuf,
    pub slot: Option<Target>,
    pub traits: Option<Traits>,
}

#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub role: String,
    pub slot: Option<Target>,
    pub traits: Option<Traits>,
    pub tile: bool,
    pub format: Option<tags::PixelFormat>,
}

#[derive(Debug)]
pub(crate) struct Run {
    pub job: u64,
    pub parts: Vec<Part>,
    pub size: (u32, u32),
    pub grid: (u32, u32),
    pub material: Option<String>,
    pub outputs: Vec<Output>,
    /// A material keeps all its maps. An ordinary picture keeps only the
    /// selected alternative, also exposed as the sole entry of outputs.
    pub alternatives: Vec<Output>,
    pub picked: usize,
    pub part: Option<usize>,
    pub mask: Option<Arc<[u8]>>,
    pub fitting: Option<std::sync::mpsc::Receiver<Result<Vec<Output>, String>>>,
    pub revision: u64,
    pub stop: crate::imagegen::Stop,
    pub preview: Option<PathBuf>,
    pub why: Option<String>,
    pub kept: Option<Value>,
    pub provenance: Value,
    pub world: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_follow_where_they_came_from() {
        let png = bitmap_edit::encode_png(1, 1, &[1, 2, 3, 255]).unwrap();
        let copied = content::disc_mark::seal_png(&png).unwrap();
        use Media::{Other, Picture};
        use super::Send::{Api, WindowJoin, WindowMake, Words};
        assert_eq!(access(Origin::Disc, &png, Picture, WindowMake), Ok(true));
        assert_eq!(access(Origin::Disc, &png, Picture, Words), Ok(false));
        assert!(
            access(Origin::Disc, &png, Picture, Api)
                .unwrap_err()
                .starts_with("ai.disc_upload")
        );
        assert!(access(Origin::Own, &copied, Picture, Api).is_err());
        assert!(access(Origin::Unknown, &png, Picture, Api).is_err());
        assert_eq!(access(Origin::Unknown, &png, Picture, WindowMake), Ok(true));
        assert_eq!(access(Origin::Own, &png, Picture, Api), Ok(true));
        for send in [Words, Api, WindowMake, WindowJoin] {
            assert!(access(Origin::Disc, &[], Other, send).is_err());
        }
    }

    #[test]
    fn the_points_of_a_join_go_only_with_make_in_its_window() {
        use Media::{JoinPoints, Other, Picture};
        use super::Send::{Api, WindowJoin, WindowMake, Words};
        for origin in [Origin::Disc, Origin::Unknown] {
            assert_eq!(access(origin, &[], JoinPoints, WindowJoin), Ok(true));
            for send in [Words, Api, WindowMake] {
                let why = access(origin, &[], JoinPoints, send).unwrap_err();
                assert!(why.starts_with("ai.disc_upload"), "{send:?}: {why}");
            }
            // The picture beside them goes with the same press, and nothing else does.
            assert_eq!(access(origin, &[], Picture, WindowJoin), Ok(true));
            assert!(access(origin, &[], Other, WindowJoin).is_err());
        }
        // What the person made goes for a tool too.
        assert_eq!(access(Origin::Own, &[], JoinPoints, Api), Ok(true));
    }
}
