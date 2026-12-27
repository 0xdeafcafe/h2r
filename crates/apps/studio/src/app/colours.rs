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
//!  found ─> kit::colour::many ─ told ─> writes ─> one step of Undo
//! ```
//!
//! The kit has the look of it and no files or tags. [`serve`] goes between
//! the two once a frame.

use std::rc::Rc;
use std::time::Duration;

use reference_kit::sample::{Rect, Rgba};
use timeline::host_clock::Instant;

use super::tag_doc::ManyWrites;
use super::{App, TagAction, tag_api};
use crate::app::edit_target::TagsOf;
use crate::fields::colour as form;
use crate::ui::kit::colour::Colour;
use crate::ui::kit::colour::many::{self, Item, Told};
use crate::ui::kit::colour::swatches::{self, Ask, Set, Source, Swatch};

pub(crate) mod found;
mod game;
mod own;
pub(crate) mod pictures;
mod sort;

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

/// Colours being changed together.
struct Many {
    run: u64,
    items: Vec<Found>,
    of: TagsOf,
    /// The map the tags are of, and which load of it.
    map: (Option<String>, Option<u64>),
    /// Some of them are the level's own sky's or water's, so all are in the
    /// step of the level's documents.
    docs: bool,
    label: String,
}

#[derive(Default)]
pub(crate) struct Colours {
    tag: Gathered,
    level: Gathered,
    own: own::Open,
    game: game::Game,
    many: Option<Many>,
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
    if swatches::wanted().is_some() {
        let sets = app.colour_sets();
        swatches::busy(app.colours.game.said());
        swatches::put(Rc::new(sets));
    }
}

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
            Ask::Make(swatches) => self.colours_make("Colours", &swatches).map(drop),
            Ask::Put { set, colour } => self.colours_put(&set, &Swatch { colour, name: String::new() }),
            Ask::Take { set, n } => self.colours_take(&set, n),
            Ask::Rename { set, name } => self.colours_rename(&set, &name),
            Ask::Remove { set } => self.colours_remove(&set),
            Ask::Picture => {
                let picked = crate::ui::file_dialog::FileDialog::new()
                    .set_title("Choose a picture to take colours from")
                    .add_filter("Picture", &["png", "jpg", "jpeg"])
                    .pick_file();
                picked.map_or(Ok(()), |file| self.colours_from_picture(&file).map(drop))
            }
            Ask::Read => self.game_colours_read(),
            Ask::Many(source) => self.colours_many(source),
        }
    }

    /// Makes a set of a picture's colours, in the open package. Answers its
    /// id.
    pub(crate) fn colours_from_picture(&mut self, file: &std::path::Path) -> Result<String, String> {
        let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let picture = image::load_from_memory(&bytes).map_err(|e| format!("{}: {e}", file.display()))?.to_rgba8();
        let swatches = of_picture(picture.width(), picture.height(), picture.as_raw());
        if swatches.is_empty() {
            return Err(format!("{} has nothing in it to see", file.display()));
        }
        let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default().replace(['_', '-'], " ");
        self.colours_make(&name, &swatches)
    }

    /// Opens the pane that changes all the colours of a source together.
    fn colours_many(&mut self, source: Source) -> Result<(), String> {
        let (whose, title) = match source {
            Source::Tag => {
                let tag = self.front_tag_doc().ok_or("Open a tag to change its colours")?;
                (Whose::Tag(tag), format!("Colours of {}", tag_api::display_name(self.shown_tags(), tag)))
            }
            Source::Level => (Whose::Level, "Colours of this level".to_owned()),
            _ => return Err("Only a tag's colours and a level's are changed together".into()),
        };
        let (of, items) = self.colours_of(whose);
        if items.is_empty() {
            return Err("It has no colours".into());
        }
        let shown = items
            .iter()
            .enumerate()
            .map(|(n, f)| Item { key: n.to_string(), name: f.name.clone(), group: f.group.clone(), colour: f.colour, most: f.most })
            .collect();
        many::open(&title, shown);
        self.colours_begin(of, items);
        Ok(())
    }

    /// The colours there are to change together, and whose document the
    /// tags among them are in.
    pub(crate) fn colours_of(&self, whose: Whose) -> (TagsOf, Vec<Found>) {
        match whose {
            Whose::Tag(tag) => (self.shown_of(), found::of_tag(self.shown_tags(), tag)),
            Whose::Level => (TagsOf::Open, found::of_level(self)),
        }
    }

    /// The change the next colours are a part of: one step of Undo.
    fn colours_begin(&mut self, of: TagsOf, items: Vec<Found>) {
        self.colours.runs += 1;
        let docs = items.iter().any(|f| !matches!(f.place, found::Place::Field { .. } | found::Place::Stop { .. }));
        self.colours.many = Some(Many {
            run: RUNS | self.colours.runs,
            items,
            of,
            map: self.colours_map(of),
            docs,
            label: "change colours together".into(),
        });
    }

    fn colours_map(&self, of: TagsOf) -> (Option<String>, Option<u64>) {
        match of {
            TagsOf::Browsed => (self.browsing().map(str::to_owned), None),
            TagsOf::Open => (self.session.map_name().map(str::to_owned), self.tags.for_rev),
        }
    }

    fn colours_follow_many(&mut self) {
        let told = many::told();
        let Some(m) = &self.colours.many else { return };
        if self.colours_map(m.of) != m.map {
            many::close();
            self.colours.many = None;
            return;
        }
        for told in told {
            let done = match told {
                Told::Now { to, back } => self.colours_many_now(&to, &back),
                Told::Keep => {
                    self.colours.many = None;
                    Ok(())
                }
                Told::Back => {
                    let done = self.colours_many_back();
                    self.colours.many = None;
                    done
                }
            };
            if let Err(why) = done {
                self.error(why);
            }
        }
        if !many::is_open() {
            self.colours.many = None;
        }
    }

    /// Makes `to` the colours beside them, and those in `back` what they
    /// were.
    fn colours_many_now(&mut self, to: &[(String, Colour)], back: &[String]) -> Result<(), String> {
        let Some(m) = self.colours.many.take() else { return Ok(()) };
        let item = |key: &str| key.parse::<usize>().ok().and_then(|n| m.items.get(n));
        let mut all: Vec<(&Found, Colour)> = to.iter().filter_map(|(key, c)| Some((item(key)?, *c))).collect();
        all.extend(back.iter().filter_map(|key| item(key).map(|f| (f, f.colour))));
        let done = self.colours_write(&m, &all);
        self.colours.many = Some(m);
        done
    }

    fn colours_write(&mut self, m: &Many, to: &[(&Found, Colour)]) -> Result<(), String> {
        let writes = found::writes(self, self.tags_of(m.of), to)?;
        if m.docs {
            return self.level_colours_change(m.run, &writes.sky, &writes.water, writes.tags);
        }
        self.run_tag_on(m.of, TagAction::WriteMany(ManyWrites { label: m.label.clone(), run: m.run, writes: writes.tags }));
        Ok(())
    }

    /// All of them as they were, with no step of Undo where nothing was done
    /// since.
    fn colours_many_back(&mut self) -> Result<(), String> {
        let Some(m) = self.colours.many.take() else { return Ok(()) };
        let taken = if m.docs { self.level_colours_take_back(m.run)? } else { self.tags_of_mut(m.of).take_back(m.run) };
        if taken {
            if m.of == TagsOf::Open {
                self.push_tag_patches();
            }
            return Ok(());
        }
        let all: Vec<(&Found, Colour)> = m.items.iter().map(|f| (f, f.colour)).collect();
        self.colours_write(&m, &all)
    }

    /// Shifts many colours at once and keeps it: one step of Undo. `which`
    /// takes some of them by their place in the list; none is all. Answers
    /// how many there were to shift.
    pub(crate) fn colours_shift(&mut self, whose: Whose, which: Option<&[usize]>, shift: many::Shift) -> Result<usize, String> {
        if many::is_open() {
            return Err("many colours are being changed by hand: keep them or put them back first".into());
        }
        let (of, items) = self.colours_of(whose);
        if let Some(n) = which.into_iter().flatten().find(|n| **n >= items.len()) {
            return Err(format!("there is no colour {n}: it has {}", items.len()));
        }
        let to: Vec<(String, Colour)> = items
            .iter()
            .enumerate()
            .filter(|(n, _)| which.is_none_or(|w| w.contains(n)))
            .map(|(n, f)| (n.to_string(), shift.of(f.colour, f.most)))
            .collect();
        let before = self.log_mark();
        self.colours_begin(of, items);
        let done = self.colours_many_now(&to, &[]);
        self.colours.many = None;
        done?;
        // A tag that does not take it says so in the log.
        match self.logged_since(before).into_iter().find(|(is_error, _)| *is_error) {
            Some((_, why)) => Err(why),
            None => Ok(to.len()),
        }
    }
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
    fn the_same_colour_twice_is_one_swatch_by_its_first_name() {
        let swatch = |strength, name: &str| Swatch { colour: Colour { strength, ..Colour::plain([0.5; 3]) }, name: name.into() };
        let all = once([swatch(1.0, "Lamp"), swatch(1.0, "Glow"), swatch(4.0, "Sun")]);
        assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Lamp", "Sun"]);
    }
}
