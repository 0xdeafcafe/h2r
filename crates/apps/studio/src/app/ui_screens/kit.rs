//! The kit in pictures, for the pane that offers it
//! (docs/apps/studio/design/hud-ui.md, "Kit"): each view of it with sample
//! words, each part alone on a page, and each icon of the catalogue on what
//! it will stand on. Drawn as they are asked for, and kept until the disc is
//! another.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use anyhow::anyhow;
use timeline::host_clock::Instant;

use super::{UiScreens, edit, place_of};
use crate::app::map_pack::Picture;
use crate::app::screen_kit::ui_kit::data::ScreenDoc;
use crate::app::screen_kit::ui_kit::icons::Icon;
use crate::app::screen_kit::ui_kit::parts;
use crate::app::screen_kit::ui_kit::preview::{Canvas, From, render_view_where};
use crate::app::screen_kit::ui_kit::spec::ScreenSpec;
use crate::app::screen_kit::ui_kit::views::{self, Options};

/// How much of a screen an icon is shown on, in its pixels.
const GROUND: [u32; 2] = [56, 32];
/// The samples kept: those of every view, and of the options and the parts
/// looked at since.
const SAMPLES: usize = 64;

/// A view drawn with sample words, and the number of its drawing.
pub type Sample = (u64, Result<Arc<Picture>, String>);

/// What icons stand on: the panel of a message, and the row of a list that
/// has the focus.
#[derive(Clone, Debug)]
pub struct Grounds {
    pub panel: Arc<Picture>,
    pub row: Arc<Picture>,
}

#[derive(Default)]
pub(super) struct Kept {
    samples: BTreeMap<String, Sample>,
    count: u64,
    /// None in it: the menu's map has no such picture.
    icons: HashMap<String, Option<Arc<Picture>>>,
    grounds: Option<Option<Grounds>>,
    /// The current menu without one picture, or with a font mark added.
    trial: Option<(u64, String, Option<char>, Arc<Picture>)>,
}

fn key(view: &str, options: &Options) -> String {
    options.iter().fold(view.to_owned(), |key, (name, value)| format!("{key} {name}={value}"))
}

fn spec_of(doc: &ScreenDoc) -> Result<ScreenSpec, String> {
    views::spec_of(doc, 0, false).map_err(|e| e.to_string())
}

/// `size` pixels of `from` round the middle of `at` (left, top, wide, tall).
fn part(from: &Canvas, [x, y, w, h]: [i32; 4], [wide, tall]: [u32; 2]) -> Picture {
    let start = |at: i32, of: i32, size: u32, all: u32| ((at + of / 2).max(0) as u32).saturating_sub(size / 2).min(all.saturating_sub(size));
    let (wide, tall) = (wide.min(from.width), tall.min(from.height));
    let (left, top) = (start(x, w, wide, from.width), start(y, h, tall, from.height));
    let mut rgba = Vec::with_capacity((wide * tall * 4) as usize);
    for row in top..top + tall {
        let at = ((row * from.width + left) * 4) as usize;
        rgba.extend_from_slice(&from.rgba[at..at + (wide * 4) as usize]);
    }
    Picture { width: wide, height: tall, rgba }
}

/// What is behind widget `of` on the sample of `view`, without its words.
fn ground(from: &From<'_>, view: &str, of: impl FnOnce(Option<&str>) -> String) -> Option<Picture> {
    let spec = views::sample(view, &Options::new()).ok()?;
    let v = from.view(&spec, "sample").ok()?;
    let on = v.widget(&of(v.focus.as_deref()))?.pixels();
    let drawn = render_view_where(&v, from.source(), &|w| w.text().is_none(), false);
    // A row is no taller than what it shows.
    let tall = GROUND[1].min(u32::try_from(on[3]).unwrap_or(0).max(8));
    Some(part(&drawn, on, [GROUND[0] * tall / GROUND[1], tall]))
}

impl UiScreens {
    /// Draw the target again, leaving the document and its undo stack alone.
    /// The caller takes just the target's rectangle from this picture. A
    /// transparent replacement must show the panel beneath the old image.
    pub(crate) fn icon_trial(&mut self, id: &str, glyph: Option<char>) -> Option<Arc<Picture>> {
        let rev = self.shot()?.rev;
        if let Some((at, piece, mark, picture)) = &self.gallery.kit.trial
            && (*at, piece.as_str(), *mark) == (rev, id, glyph)
        {
            return Some(picture.clone());
        }
        let shot = self.shot()?;
        let mut view = shot.view.as_ref().or(shot.retail_view.as_ref())?.clone();
        if let Some(c) = glyph {
            let w = view.widgets.iter_mut().find(|w| w.id == id)?;
            let super::Kind::Text { text, .. } = &mut w.kind else { return None };
            if !text.is_empty() {
                text.push(' ');
            }
            text.push(c);
        }
        let c = self.drawn(("an icon trial", rev), |s| {
            let from = s.shown_disc().map_or(From::Synthetic, From::Disc);
            Ok(render_view_where(&view, from.source(), &|w| glyph.is_some() || w.id != id, false))
        })?.ok()?;
        let picture = Arc::new(Picture { width: c.width, height: c.height, rgba: c.rgba });
        self.gallery.kit.trial = Some((rev, id.to_owned(), glyph, picture.clone()));
        Some(picture)
    }

    /// View `view` of the kit with `options`, if it is drawn.
    pub fn sample(&self, view: &str, options: &Options) -> Option<&Sample> {
        self.gallery.kit.samples.get(&key(view, options))
    }

    /// Draws it. Whether it is there: not while the disc's bytes for it are
    /// on their way.
    pub fn draw_sample(&mut self, view: &str, options: &Options) -> bool {
        let key = key(view, options);
        if self.gallery.kit.samples.contains_key(&key) {
            return true;
        }
        self.draw_spec(key, None, || views::sample(view, options))
    }

    /// What part `name` is kept as, as it is now.
    pub fn part_key(&self, name: &str) -> String {
        format!("part {name} {}", self.edit.ours.parts_rev())
    }

    /// Draws part `name` alone. Whether it is there ([`Self::page`]).
    pub fn draw_part(&mut self, name: &str) -> bool {
        let key = self.part_key(name);
        self.page(&key).is_some() || self.draw_spec(key, None, || spec_of(&parts::sample(name)?))
    }

    /// What was drawn as `key`.
    pub fn page(&self, key: &str) -> Option<&Sample> {
        self.gallery.kit.samples.get(key)
    }

    /// Draws `doc`, with the words of its file, as `key`. Whether it is there.
    pub fn draw_page(&mut self, key: &str, doc: &ScreenDoc) -> bool {
        self.page(key).is_some() || self.draw_spec(key.to_owned(), Some(doc), || spec_of(doc))
    }

    /// Draws what `spec` gives, `doc` in place of the screen of its name.
    fn draw_spec(&mut self, key: String, doc: Option<&ScreenDoc>, spec: impl FnOnce() -> Result<ScreenSpec, String>) -> bool {
        let mut docs = self.shown_docs();
        docs.extend(doc.map(|doc| (doc.screen.clone(), doc.clone())));
        let made = self.drawn(("a view of the kit", place_of(&key)), |s| {
            edit::ours::with_docs(&docs, || {
                let spec = spec().map_err(|why| anyhow!(why))?;
                let from = s.disc().map_or(From::Synthetic, From::Disc);
                Ok(from.draw(&spec, "sample")?.1)
            })
        });
        let Some(made) = made else { return false };
        let kit = &mut self.gallery.kit;
        if kit.samples.len() >= SAMPLES {
            // The options tried first are the ones least likely to come back.
            let old = kit.samples.iter().filter(|(k, _)| k.contains(' ')).min_by_key(|(_, (n, _))| *n).map(|(k, _)| k.clone());
            old.and_then(|k| kit.samples.remove(&k));
        }
        kit.count += 1;
        let picture = made.map(|c| Arc::new(Picture { width: c.width, height: c.height, rgba: c.rgba })).map_err(|e| format!("{e:#}"));
        kit.samples.insert(key, (kit.count, picture));
        true
    }

    /// The picture of an icon, once [`Self::draw_icons`] has read it: `None`
    /// in it is one the menu's map does not have.
    pub fn icon(&self, name: &str) -> Option<Option<Arc<Picture>>> {
        self.gallery.kit.icons.get(name).cloned()
    }

    /// Reads the pictures of `wanted` that are not read yet, until `budget`
    /// is spent.
    pub fn draw_icons(&mut self, wanted: &[&Icon], budget: Duration) {
        let start = Instant::now();
        for icon in wanted {
            if self.gallery.kit.icons.contains_key(&icon.name) {
                continue;
            }
            let read = self.drawn(("the icons", 0), |s| Ok(s.disc().and_then(|d| d.icon(&icon.art))));
            // Its bytes are on their way, and so are those of the rest.
            let Some(read) = read else { return };
            let picture = read.ok().flatten().map(|i| Arc::new(Picture { width: i.width, height: i.height, rgba: i.rgba }));
            self.gallery.kit.icons.insert(icon.name.clone(), picture);
            if start.elapsed() >= budget {
                return;
            }
        }
    }

    /// What icons stand on in the game's menus. Nothing while it is read, or
    /// where it could not be drawn.
    pub fn grounds(&mut self) -> Option<Grounds> {
        if self.gallery.kit.grounds.is_none() {
            let made = self.drawn(("what an icon stands on", 0), |s| {
                let from = s.disc().map_or(From::Synthetic, From::Disc);
                let panel = ground(&from, "message", |_| "body".to_owned());
                let row = ground(&from, "list", |focus| format!("{}.art.0", focus.unwrap_or_default()));
                Ok(panel.zip(row).map(|(panel, row)| Grounds { panel: Arc::new(panel), row: Arc::new(row) }))
            });
            self.gallery.kit.grounds = Some(made?.ok().flatten());
        }
        self.gallery.kit.grounds.clone().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::screen_kit::ui_kit::icons;
    use crate::app::screen_kit::ui_kit::views::OptionValue;

    #[test]
    fn a_part_is_round_the_middle_and_stays_on_the_picture() {
        let mut from = Canvas::new(8, 4, [0, 0, 0, 255]);
        from.rgba[(8 + 5) * 4] = 9;
        let got = part(&from, [4, 0, 3, 3], [2, 2]);
        assert_eq!([got.width, got.height], [2, 2]);
        assert_eq!(got.rgba.iter().position(|v| *v == 9), Some((2 + 1) * 4), "one down and one across");
        let got = part(&from, [7, 3, 40, 40], [4, 9]);
        assert_eq!([got.width, got.height], [4, 4], "no more than there is");
        assert_eq!(got.rgba.len(), 4 * 4 * 4);
    }

    #[test]
    fn every_view_is_drawn_with_no_disc_and_once() {
        let mut ui = UiScreens::default();
        for view in views::all() {
            assert!(ui.sample(view.name, &Options::new()).is_none());
            assert!(ui.draw_sample(view.name, &Options::new()));
            let (n, picture) = ui.sample(view.name, &Options::new()).unwrap().clone();
            let picture = picture.unwrap_or_else(|why| panic!("{}: {why}", view.name));
            assert_eq!(picture.rgba.len() as u32, picture.width * picture.height * 4);
            assert!(ui.draw_sample(view.name, &Options::new()));
            assert_eq!(ui.sample(view.name, &Options::new()).unwrap().0, n, "{} is kept", view.name);
        }
    }

    #[test]
    fn every_part_is_drawn_alone_and_a_page_as_its_file_has_it() {
        let mut ui = UiScreens::default();
        for part in parts::all() {
            assert!(ui.draw_part(&part.name));
            let picture = ui.page(&ui.part_key(&part.name)).unwrap().1.clone();
            assert!(picture.is_ok_and(|p| p.rgba.iter().any(|v| *v != p.rgba[0])), "{}", part.name);
        }
        let doc = crate::app::screen_kit::ui_kit::data::screen("layout.list").unwrap();
        assert!(ui.draw_page("change layout.list", &doc));
        assert!(ui.page("change layout.list").unwrap().1.is_ok());
    }

    #[test]
    fn a_view_with_other_options_is_another_picture() {
        let mut ui = UiScreens::default();
        let right: Options = [("place".to_owned(), OptionValue::Choice("right".to_owned()))].into_iter().collect();
        assert!(ui.draw_sample("list", &Options::new()) && ui.draw_sample("list", &right));
        let of = |options: &Options| ui.sample("list", options).unwrap().1.clone().unwrap();
        assert_ne!(of(&Options::new()).rgba, of(&right).rgba);
    }

    #[test]
    fn an_icon_stands_on_a_panel_and_on_a_row() {
        let grounds = UiScreens::default().grounds().expect("both are found on the samples");
        assert_ne!(grounds.panel, grounds.row);
        assert!(grounds.row.height <= GROUND[1]);
    }

    #[test]
    fn with_no_disc_an_icon_has_no_picture_and_is_not_asked_for_again() {
        let mut ui = UiScreens::default();
        let all: Vec<&Icon> = icons::all().iter().take(3).collect();
        ui.draw_icons(&all, Duration::from_secs(9));
        assert!(all.iter().all(|i| ui.icon(&i.name) == Some(None)));
    }
}
