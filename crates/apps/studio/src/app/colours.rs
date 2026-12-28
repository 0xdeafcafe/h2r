//! Colours in Studio: the sets the colour picker's swatches show, a set made
//! from a picture, and many colours changed together
//! (docs/apps/studio/design/colour.md).
//!
//! ```text
//!  the tag in front ──┐
//!  the level ─────────┤
//!  recent (layout) ───┼─> sets ─> kit::colour::swatches ─ asks ─> here
//!  the package's own ─┤
//!  the disc ──────────┘
//!  found, pictures ─> kit::colour::many ─ told ─> together ─> one step of Undo
//! ```
//!
//! The kit has the look of it and no files or tags. [`serve`] goes between
//! the two once a frame.

use std::rc::Rc;
use std::time::Duration;

use key_curves::Ease;
use reference_kit::sample::{Rect, Rgba};
use timeline::host_clock::Instant;

use super::App;
use crate::fields::colour as form;
use crate::ui::kit::colour::{Clip, ClipStop, Colour, Kept, many};
use crate::ui::kit::colour::swatches::{self, Ask, Set, Source, Swatch};

pub(crate) mod compare;
pub(crate) mod found;
mod game;
mod own;
pub(crate) mod pictures;
mod sort;
mod sheet;
pub(crate) mod together;

use found::Found;

/// The tag's and the level's colours are gathered again this long after the
/// last time at most: a drag changes the tags every frame.
const AGAIN: Duration = Duration::from_millis(400);
/// Colours made out of a picture.
const OF_PICTURE: usize = 12;
/// Undo steps of a run are told from a field's by this.
const RUNS: u64 = 0xC010_0000_0000_0000;

/// Which document, and at which change.
type Seen = (Option<u32>, u64, u64, u64);

/// The colours of the tag in front, or of the level, as they were.
#[derive(Default)]
struct Gathered {
    of: Option<Seen>,
    at: Option<Instant>,
    swatches: Vec<Swatch>,
}

impl Gathered {
    /// Whether to gather again for `now`: at once for another thing, and
    /// after a while for the same thing changed.
    fn is_due(&mut self, now: Seen) -> bool {
        let same_thing = self.of.is_some_and(|was| was.0 == now.0 && was.3 == now.3);
        if self.of == Some(now) || same_thing && self.at.is_some_and(|at| at.elapsed() < AGAIN) {
            return false;
        }
        (self.of, self.at) = (Some(now), Some(Instant::now()));
        true
    }
}

/// Whose colours are changed together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Whose {
    /// A tag's, of the map whose tags show. An effect has its particles'.
    Tag(map::TagId),
    /// The open level's: its sky, water, fog and lights.
    Level,
}

#[derive(Default)]
pub(crate) struct Colours {
    tag: Gathered,
    level: Gathered,
    own: own::Open,
    game: game::Game,
    many: Option<together::Many>,
    compare: compare::Compare,
    runs: u64,
    pub(crate) pictures: pictures::Pictures,
}

impl Colours {
    /// Whether many colours of the level's own sky and water are being
    /// changed: Undo is theirs then.
    pub(super) fn on_level_docs(&self) -> bool {
        self.many.as_ref().is_some_and(|m| m.docs)
    }
}

/// No two the same, each by the first name it has.
fn once(all: impl IntoIterator<Item = Swatch>) -> Vec<Swatch> {
    let mut out: Vec<Swatch> = Vec::new();
    for s in all {
        if !out.iter().any(|o| o.colour.bytes() == s.colour.bytes() && o.colour.strength == s.colour.strength) {
            out.push(s);
        }
    }
    out
}

fn swatch(f: Found) -> Swatch {
    Swatch { name: if f.group.is_empty() { f.name } else { format!("{}, {}", f.group, f.name) }, colour: f.colour }
}

/// Goes between the kit's colours and Studio, once a frame.
pub(crate) fn serve(app: &mut App) {
    for ask in swatches::asks() {
        if let Err(why) = app.colours_answer(ask) {
            app.error(why);
        }
    }
    app.colours_follow_many();
    app.pictures_follow();
    if swatches::wanted() {
        let sets = app.colour_sets();
        swatches::put_gradients(Rc::new(app.own_gradients()));
        swatches::busy(app.colours.game.said());
        swatches::put(Rc::new(sets));
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Every set there is: recent, the tag in front, the level, the
    /// package's own and the game's.
    pub(crate) fn colour_sets(&mut self) -> Vec<Set> {
        let one = |key: &str, name: &str, source, swatches| Set { key: key.to_owned(), name: name.to_owned(), source, swatches };
        let recent = self.tag_fields.recent_colours.iter().filter_map(|text| form::remembered(text));
        let recent = recent.map(|colour| Swatch { colour, name: String::new() }).collect();
        let mut sets = vec![one("recent", "Recent", Source::Recent, recent)];

        let tag = self.front_tag_doc();
        let doc = self.shown_tags();
        let now = (tag.map(|t| t.0), doc.rev(), 0, doc.for_rev.unwrap_or_default());
        if self.colours.tag.is_due(now) {
            let all = tag.map(|tag| found::of_tag(self.shown_tags(), tag)).unwrap_or_default();
            self.colours.tag.swatches = once(all.into_iter().map(swatch));
        }
        sets.push(one("tag", "This tag", Source::Tag, self.colours.tag.swatches.clone()));

        let now = (None, self.tags.rev(), self.pairing.environment.own.rev(), self.tags.for_rev.unwrap_or_default());
        if self.colours.level.is_due(now) {
            self.colours.level.swatches = once(found::of_level(self).into_iter().map(swatch));
        }
        sets.push(one("level", "This level", Source::Level, self.colours.level.swatches.clone()));

        match self.own_colours() {
            Ok(own) => sets.extend(own),
            // Said once: the sets are asked for again and again.
            Err(why) if self.colours.own.is_news(&why) => self.error(why),
            Err(_) => {}
        }
        sets.extend(self.game_colours());
        sets
    }

    fn colours_answer(&mut self, ask: Ask) -> Result<(), String> {
        match ask {
            Ask::Used(c) => {
                form::remember(&mut self.tag_fields.recent_colours, &form::to_remember(c));
                Ok(())
            }
            Ask::Keep(colour) => self.colours_keep(colour),
            Ask::KeepGradient(clip) => self.gradient_keep("Gradient", &clip).map(drop),
            Ask::RenameGradient { key, name } => {
                swatches::rename_answer(&key, self.gradient_rename(&key, &name));
                Ok(())
            }
            Ask::DropGradient { key } => self.gradient_drop(&key),
            Ask::GradientPicture => pick_picture().map_or(Ok(()), |file| self.gradient_from_picture(&file).map(drop)),
            Ask::Make(swatches) => self.colours_make("Colours", &swatches).map(drop),
            Ask::Put { set, colour } => self.colours_put(&set, &Swatch { colour, name: String::new() }),
            Ask::Take { set, n } => self.colours_take(&set, n),
            Ask::Rename { set, name } => {
                swatches::rename_answer(&set, self.colours_rename(&set, &name));
                Ok(())
            }
            Ask::Remove { set } => self.colours_remove(&set),
            Ask::Picture => pick_picture().map_or(Ok(()), |file| self.colours_from_picture(&file).map(drop)),
            Ask::Read => self.game_colours_read(),
            Ask::Many(source) => self.colours_many(source),
            Ask::Find(source, colour) => {
                // One that is open keeps what was done in it.
                if !many::is_open() {
                    self.colours_many(source)?;
                }
                many::find(colour);
                Ok(())
            }
        }
    }

    /// Makes a set of a picture's colours, in the open package. Answers its
    /// id.
    pub(crate) fn colours_from_picture(&mut self, file: &std::path::Path) -> Result<String, String> {
        let (name, swatches) = read_picture(file)?;
        self.colours_make(&name, &swatches)
    }

    /// Keeps a gradient of a picture's colours from dark to light. Answers
    /// its id.
    pub(crate) fn gradient_from_picture(&mut self, file: &std::path::Path) -> Result<String, String> {
        let (name, swatches) = read_picture(file)?;
        self.gradient_keep(&name, &dark_to_light(&swatches))
    }
}

fn pick_picture() -> Option<std::path::PathBuf> {
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Choose a picture to take colours from")
        .add_filter("Picture", &["png", "jpg", "jpeg"])
        .pick_file()
}

/// A picture's name in words, and its colours.
fn read_picture(file: &std::path::Path) -> Result<(String, Vec<Swatch>), String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let picture = image::load_from_memory(&bytes).map_err(|e| format!("{}: {e}", file.display()))?.to_rgba8();
    let swatches = of_picture(picture.width(), picture.height(), picture.as_raw());
    if swatches.is_empty() {
        return Err(format!("{} has nothing in it to see", file.display()));
    }
    Ok((file.file_stem().and_then(|s| s.to_str()).unwrap_or_default().replace(['_', '-'], " "), swatches))
}

/// The colours that are most of a picture, from its darkest at the start to
/// its lightest at the end, the same way apart.
fn dark_to_light(swatches: &[Swatch]) -> Clip {
    const STOPS: usize = 5;
    let light = |c: Colour| 0.299 * c.shown[0] + 0.587 * c.shown[1] + 0.114 * c.shown[2];
    let mut all: Vec<Colour> = swatches.iter().take(STOPS).map(|s| s.colour).collect();
    all.sort_by(|a, b| light(*a).total_cmp(&light(*b)));
    if let [one] = all[..] {
        all.push(one);
    }
    let last = all.len().saturating_sub(1).max(1) as f64;
    let stop = |(n, c): (usize, &Colour)| ClipStop { at: n as f64 / last, colour: Kept::Screen.write(*c), ease: Ease::Linear, half: None };
    Clip { kept: Kept::Screen, stops: all.iter().enumerate().map(stop).collect() }
}

/// The colours of a picture, the most of it first.
fn of_picture(width: u32, height: u32, pixels: &[u8]) -> Vec<Swatch> {
    let all = Rect::from_xywh([0, 0, width, height]);
    let found = Rgba { width, height, pixels }.palette(all, OF_PICTURE);
    let of = |s: reference_kit::sample::Swatch| {
        let [r, g, b, _] = form::parse_hex(&s.srgb)?;
        Some(Swatch { colour: Colour::plain([r, g, b]), name: format!("{:.0}% of the picture", s.share * 100.0) })
    };
    found.into_iter().filter_map(of).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_gives_what_there_is_most_of_first() {
        let mut picture = image::RgbaImage::from_pixel(40, 40, image::Rgba([20, 40, 200, 255]));
        for (x, y) in (0..40).flat_map(|x| (0..10).map(move |y| (x, y))) {
            picture.put_pixel(x, y, image::Rgba([250, 120, 10, 255]));
        }
        let found = of_picture(40, 40, picture.as_raw());
        let near = |s: &Swatch, to: [u8; 3]| s.colour.bytes().iter().zip(to).all(|(a, b)| a.abs_diff(b) < 12);
        assert!(near(&found[0], [20, 40, 200]) && near(&found[1], [250, 120, 10]), "{found:?}");
        assert_eq!(found[0].name, "75% of the picture");
    }

    #[test]
    fn a_picture_s_gradient_goes_from_its_dark_to_its_light() {
        let of = |v: f32| Swatch { colour: Colour::plain([v; 3]), name: String::new() };
        let clip = dark_to_light(&[of(0.5), of(1.0), of(0.0)]);
        assert_eq!(clip.stops.iter().map(|s| (s.at, s.colour[0])).collect::<Vec<_>>(), [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)]);
        assert_eq!(dark_to_light(&[of(0.5)]).stops.len(), 2, "one colour is one from end to end");
    }

    #[test]
    fn the_same_colour_twice_is_one_swatch_by_its_first_name() {
        let swatch = |strength, name: &str| Swatch { colour: Colour { strength, ..Colour::plain([0.5; 3]) }, name: name.into() };
        let all = once([swatch(1.0, "Lamp"), swatch(1.0, "Glow"), swatch(4.0, "Sun")]);
        assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Lamp", "Sun"]);
    }
}
