//! Pixels in and out: a file brought in or written out, and what is copied
//! and put down again.

use std::path::PathBuf;

use bitmap_edit::{Mask, Rect};
use map::TagId;

use super::hand::Brush;
use super::sheet::{doc, picked};
use crate::app::App;
#[cfg(feature = "native")]
use crate::app::picture_files::KINDS;
use crate::app::picture_files;
use crate::app::texture_editor::Clip;
use crate::app::textures::BitmapAction;
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;

/// What a picture's file is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum For {
    /// A layer of the picture in front.
    Layer,
    Brush,
    /// The emblem that is put down.
    Decal,
    /// One to make others like.
    #[cfg(feature = "native")]
    Make,
    /// A picture of its own.
    New,
}

/// Asks for a picture's file, for `what`. In the browser the page picks it,
/// and it is [`came`] that has it, some frames later.
#[cfg(feature = "native")]
pub(super) fn ask(_app: &mut App, _what: For) -> Option<PathBuf> {
    FileDialog::new().set_title("Bring in a picture").add_filter("Pictures", &KINDS).pick_file()
}

/// The file that was picked for `what`, once. Here [`ask`] has it.
#[cfg(feature = "native")]
pub(super) fn came(_app: &mut App, _what: For) -> Option<PathBuf> {
    None
}

#[cfg(not(feature = "native"))]
impl For {
    fn id(self) -> &'static str {
        match self {
            Self::Layer => "picture-layer",
            Self::Brush => "picture-brush",
            Self::Decal => "picture-decal",
            Self::New => "picture-new",
        }
    }
}

#[cfg(not(feature = "native"))]
pub(super) fn ask(app: &mut App, what: For) -> Option<PathBuf> {
    app.ask_picture(what.id());
    None
}

#[cfg(not(feature = "native"))]
pub(super) fn came(app: &mut App, what: For) -> Option<PathBuf> {
    app.picked_picture(what.id())
}

/// Asks where the picture in front goes, and writes it there as a PNG: what
/// its layers show, or copy `copy` as it is made from that. The smaller copy
/// that is in front is written as it is painted.
pub(super) fn write_out(app: &mut App, tag: Option<TagId>, copy: u32) -> Option<BitmapAction> {
    let Some(tag) = tag.filter(|_| app.pixels.copy == 0) else {
        write_front(app);
        return None;
    };
    let name = app.textures.open.get(&tag).map_or("picture", |o| o.name.rsplit('\\').next().unwrap_or(&o.name)).to_owned();
    #[cfg(feature = "native")]
    return Some(BitmapAction::Export { tag, layer: app.pixels.at, mip: copy, path: to_file(&name)? });
    #[cfg(not(feature = "native"))]
    {
        match app.bitmap_png(tag, app.pixels.at, copy) {
            Ok((png, _)) => app.download_picture(&name, png),
            Err(why) => app.error(why),
        }
        None
    }
}

/// Asks where the picture `name` goes.
#[cfg(feature = "native")]
fn to_file(name: &str) -> Option<PathBuf> {
    FileDialog::new().set_title("Write out the picture").set_file_name(format!("{name}.png")).add_filter("PNG", &["png"]).save_file()
}

/// As [`write_out`], for what no level has: the document in front.
fn write_front(app: &mut App) {
    let mut name = app.pixels.tag.as_deref().map_or_else(|| "picture".to_owned(), ::workspace::pixels::name_of);
    if app.pixels.copy > 0 {
        name += &format!("_copy{}", app.pixels.copy + 1);
    }
    #[cfg(feature = "native")]
    let Some(path) = to_file(&name) else { return };
    let png = app.pixels.doc.as_ref().ok_or_else(|| "No picture is open".to_owned()).and_then(|d| d.png());
    let png = png.and_then(|png| {
        if app.pixels.live.is_some() {
            content::disc_mark::seal_png(&png).ok_or_else(|| "The picture could not be marked".into())
        } else {
            Ok(png)
        }
    });
    #[cfg(feature = "native")]
    let done = png.and_then(|png| std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))).map(|()| app.info(format!("Wrote {}", path.display())));
    #[cfg(not(feature = "native"))]
    let done = png.map(|png| app.download_picture(&name, png));
    if let Err(why) = done {
        app.error(why);
    }
}

/// The picture at `path` as a brush: dark paints, light does not.
pub(super) fn brush(path: &std::path::Path) -> Result<Brush, String> {
    let (name, clip) = picture_files::open(path)?;
    Brush::of_picture(&name, [clip.width, clip.height], &clip.rgba)
}

/// How much of each pixel of `r` is selected, over its alpha.
fn through(rgba: &mut [u8], chosen: &Mask, r: Rect) {
    let (_, cover) = chosen.read_rect(r);
    for (p, much) in rgba.chunks_exact_mut(4).zip(cover) {
        p[3] = ((u32::from(p[3]) * u32::from(much) + 127) / 255) as u8;
    }
}

/// What is selected of the picked layer, or all of it.
pub(super) fn copied(app: &App) -> Result<Clip, String> {
    let d = doc(app).ok_or("No picture is open")?;
    let id = picked(app).ok_or("No layer is picked")?;
    let canvas = d.node(id).and_then(|n| n.canvas()).ok_or("This layer has no pixels of its own to copy")?;
    let r = d.selection().map_or(canvas.bounds(), Mask::covered);
    let (r, mut rgba) = canvas.read_rect(r);
    if r.is_empty() {
        return Err("Nothing is selected on this layer".to_owned());
    }
    if let Some(chosen) = d.selection() {
        through(&mut rgba, chosen, r);
    }
    Ok(Clip { width: r.w, height: r.h, rgba })
}

/// The corners of what is put down: where it was copied from while that is
/// still selected, else the middle of the picture.
pub(super) fn place(app: &App, clip: &Clip) -> Option<[[f32; 2]; 4]> {
    let r = doc(app)?.selection()?.covered();
    if (r.w, r.h) != (clip.width, clip.height) {
        return None;
    }
    let [a, b] = [[r.x, r.y], [r.right(), r.bottom()]].map(|p| p.map(|v| v as f32));
    Some([a, [b[0], a[1]], b, [a[0], b[1]]])
}
