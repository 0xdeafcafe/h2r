//! The words of a screen that is looked at (docs/apps/studio/design/hud-ui.md,
//! "Words"): in which language, or which stand in for them, what string each
//! piece has, and which do not fit their place or lack glyphs. The game's
//! screens have theirs in nine languages, in their map's tables; those of
//! ours are English alone.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use map::TagId;
use tags::localization::{Language, Localization};
use tags::say::{Say, stretched};
use tags::ui::{self as tui, MapSource, UiTag};

use super::{Bytes, Disc, Retail, RetailEdits, hook_list, retail_sample, sample_of};
use crate::ui_kit::spec;
use crate::ui_kit::view::{Kind, Metrics, View};

/// A text of one of the game's screens that is a string of its map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    /// The piece that draws it, as [`Disc::retail_view`] names it.
    pub piece: String,
    pub id: u32,
    pub name: Option<String>,
    /// Its words in the screen's own table, in the order of
    /// [`Language::ALL`].
    pub words: [Option<String>; 9],
}

/// A text that is not drawn whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub piece: String,
    /// How many pixels of it are past its place, across and down.
    pub past: [i32; 2],
    /// Characters its font has no picture of, each once.
    pub missing: Vec<char>,
}

impl Fault {
    /// What is wrong, for a person.
    pub fn text(&self) -> String {
        let mut said = Vec::new();
        let [across, down] = self.past;
        if across > 0 {
            said.push(format!("{across} px too wide for its place"));
        }
        if down > 0 {
            said.push(format!("{down} px too tall for its place"));
        }
        if !self.missing.is_empty() {
            let some: String = self.missing.iter().take(8).collect();
            let more = self.missing.len().saturating_sub(8);
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            said.push(format!("its font has no {some}{more}"));
        }
        said.join(", ")
    }
}

/// How much of a language a disc can draw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Texts it has, and those with a character no font has.
    pub texts: usize,
    pub broken: usize,
}

impl Coverage {
    /// It has words, and no font that draws them.
    pub fn no_font(&self) -> bool {
        self.texts > 0 && self.broken * 2 > self.texts
    }
}

/// What [`Disc`] keeps of the words it read.
#[derive(Default)]
pub(super) struct Kept {
    say: Say,
    tables: Option<Arc<Localization>>,
    uses: Option<Arc<HashMap<u32, Vec<(String, String)>>>>,
    coverage: BTreeMap<u8, Coverage>,
}

impl Disc {
    /// Which words its screens are drawn with.
    pub fn say(&self) -> Say {
        self.words.borrow().say
    }

    /// Draw them with others from now on. Whether that changed anything.
    pub fn set_say(&self, say: Say) -> bool {
        std::mem::replace(&mut self.words.borrow_mut().say, say) != say
    }

    /// The map's tables of words, read once.
    pub(super) fn tables(&self, m: &mut map::Map<Box<dyn Bytes>>) -> Result<Arc<Localization>> {
        if let Some(tables) = &self.words.borrow().tables {
            return Ok(tables.clone());
        }
        let tables = Arc::new(Localization::read(m)?);
        if self.whole() {
            self.words.borrow_mut().tables = Some(tables.clone());
        }
        Ok(tables)
    }

    /// The strings screen `r` draws, by the pieces that draw them, as `edits`
    /// leave it.
    pub fn retail_told(&self, r: &Retail<'_>, edits: &RetailEdits) -> Result<Vec<Told>> {
        let parts = self.retail_parts(r.tag)?;
        let mut pane = parts.screen.panes.get(r.pane).with_context(|| format!("{} has no pane {}", r.tag, r.pane))?.clone();
        let header = edits.apply(&mut pane, parts.screen.header.0);
        let mut at = Vec::new();
        if parts.screen.flags & tui::Screen::NO_HEADER == 0 {
            at.push(("title".to_owned(), header));
        }
        at.extend(pane.buttons.iter().enumerate().map(|(i, b)| (format!("button.{i}"), b.string.0)));
        at.extend(pane.text_blocks.iter().enumerate().map(|(i, t)| (format!("text.{i}"), t.string.0)));
        let (table, name, named) = parts.strings(None);
        let strings = retail_sample::Strings { text: &table, name: &name, named: &named };
        let state = retail_sample::State { sample: sample_of(r)?, pane: r.pane, strings };
        // The rows our hooks add have words of their own.
        for list in (0..pane.lists.len()).filter(|list| hook_list(r.tag, *list, edits).is_none()) {
            let rows = state.row_strings(list).into_iter().enumerate();
            at.extend(rows.filter_map(|(n, name)| Some((row_id(list, n), *parts.ids.get(&name?)?))));
        }
        let told = at.into_iter().filter(|(_, id)| *id != 0).map(|(piece, id)| Told {
            piece,
            id,
            name: parts.names.get(&id).cloned(),
            words: Language::ALL.map(|language| parts.words(id, language)),
        });
        Ok(told.collect())
    }

    /// Every screen and piece of the map that draws string `id`, by name.
    pub fn string_screens(&self, id: u32) -> Vec<(String, String)> {
        self.screen_strings().get(&id).cloned().unwrap_or_default()
    }

    fn screen_strings(&self) -> Arc<HashMap<u32, Vec<(String, String)>>> {
        if let Some(uses) = &self.words.borrow().uses {
            return uses.clone();
        }
        let mut uses: HashMap<u32, Vec<(String, String)>> = HashMap::new();
        let mut m = self.map.borrow_mut();
        let of = |t: &map::Tag| (t.group == tui::SCREEN).then(|| Some((t.id, t.name.clone()?))).flatten();
        let screens: Vec<(TagId, String)> = m.tags().iter().filter_map(of).collect();
        let mut src = MapSource::new(&mut m);
        for (tag, name) in screens {
            let Ok(UiTag::Screen(screen)) = src.decode_tag(tag).map(|d| d.tag) else { continue };
            let mut add = |id: u32, piece: String| {
                if id != 0 {
                    uses.entry(id).or_default().push((name.clone(), piece));
                }
            };
            add(screen.header.0, "title".to_owned());
            for pane in &screen.panes {
                pane.buttons.iter().enumerate().for_each(|(i, b)| add(b.string.0, format!("button.{i}")));
                pane.text_blocks.iter().enumerate().for_each(|(i, t)| add(t.string.0, format!("text.{i}")));
            }
        }
        drop(m);
        let uses = Arc::new(uses);
        if self.whole() {
            self.words.borrow_mut().uses = Some(uses.clone());
        }
        uses
    }

    /// Whether the disc's fonts draw what its map says in `language`.
    pub fn coverage(&self, language: Language) -> Coverage {
        if let Some(known) = self.words.borrow().coverage.get(&(language as u8)) {
            return known.clone();
        }
        let read = self.tables(&mut self.map.borrow_mut());
        let Ok(tables) = read else { return Coverage::default() };
        let table = tables.table(language);
        let mut drawn: HashMap<char, bool> = HashMap::new();
        let mut out = Coverage::default();
        for text in (0..table.entries().len()).filter_map(|i| table.text_at(i)).filter(|t| !t.trim().is_empty()) {
            out.texts += 1;
            let lacks = |c: char| !*drawn.entry(c).or_insert_with(|| (0..self.fonts.table.len()).any(|font| self.fonts.has(font as i16, c)));
            out.broken += usize::from(seen(&text).any(lacks));
        }
        if self.whole() {
            self.words.borrow_mut().coverage.insert(language as u8, out.clone());
        }
        out
    }

    /// The texts of `view` that do not fit their places or that a font has
    /// no picture for. The game breaks the lines of its own screens, and cuts
    /// what is left (`breaks`); those of ours come broken.
    pub fn faults(&self, view: &View, breaks: bool) -> Vec<Fault> {
        faults(view, self, breaks.then_some(&self.fonts))
    }
}

/// What row `n` of list `list` of one of the game's screens is called.
pub fn row_id(list: usize, n: usize) -> String {
    format!("row.{list}.{n}")
}

/// The characters of `text` that are drawn.
fn seen(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().filter(|c| !c.is_whitespace() && *c >= ' ' && !('\u{e405}'..='\u{e407}').contains(c))
}

/// [`Disc::faults`] with the sizes of `m`. With `fonts` the lines break as
/// the game's do.
pub fn faults(view: &View, m: &dyn Metrics, fonts: Option<&super::Fonts>) -> Vec<Fault> {
    let mut out = Vec::new();
    for w in view.widgets.iter().filter(|w| w.alpha > 0) {
        let Kind::Text { text, font, caption_scale, .. } = &w.kind else { continue };
        if text.trim().is_empty() {
            continue;
        }
        let place = w.rect();
        let [wide, tall] = [place.width(), place.height()];
        let line = m.line_height(*font);
        let scale = caption_scale.unwrap_or(1.0);
        let pixels = |n: i32| (n as f32 * scale).ceil() as i32;
        let past = match fonts {
            Some(fonts) => {
                let (lines, shown) = fonts.box_lines(*font, text, place, scale);
                let across = lines.iter().map(|l| pixels(l.width) - wide).max().unwrap_or(0);
                let left = lines.len().saturating_sub(shown);
                [across, pixels(left as i32 * line)]
            }
            None => [pixels(m.width(*font, text)) - wide, pixels(text.split('\n').count() as i32 * line) - tall],
        };
        let missing: BTreeSet<char> = seen(text).filter(|c| !m.has_glyph(*font, *c)).collect();
        let past = past.map(|v| v.max(0));
        if past != [0, 0] || !missing.is_empty() {
            out.push(Fault { piece: w.id.clone(), past, missing: missing.into_iter().collect() });
        }
    }
    out
}

/// Puts other words in place of those of `view`, a screen of ours: the
/// English drawn out, or the name of each piece, which is what its file has
/// them by. In a language they stay: there are no others.
pub fn say_over(view: &mut View, say: Say, m: &dyn Metrics) {
    let screen = view.screen.clone();
    for w in &mut view.widgets {
        let (id, place) = (w.id.clone(), w.rect());
        let Kind::Text { text, font, .. } = &mut w.kind else { continue };
        if text.trim().is_empty() {
            continue;
        }
        match say {
            Say::In(_) | Say::Longest => {}
            Say::Ids => *text = format!("{screen}.{id}"),
            Say::Stretched => {
                let long = stretched(&text.replace('\n', " "));
                let breaks = text.contains('\n') || place.height() >= 2 * m.line_height(*font);
                *text = if breaks { spec::wrap(&long, place.width(), &|t| m.width(*font, t)).join("\n") } else { long };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_kit::preview::{From, SyntheticSource};
    use crate::ui_kit::screens;

    fn example() -> View {
        From::Synthetic.view(&screens::sample("kit.example").unwrap(), "sample").unwrap()
    }

    #[test]
    fn caption_faults_measure_scaled_baselines_and_report_in_canvas_pixels() {
        let fonts = crate::ui_kit::preview::Fonts { table: Vec::new(), files: HashMap::new() };
        let mut v = example();
        v.widgets.retain(|w| w.id == "title");
        v.widgets[0].rect = [16, 0, 0, 20];
        let Kind::Text { text, caption_scale, .. } = &mut v.widgets[0].kind else { panic!() };
        *caption_scale = Some(0.5);
        *text = "abcd\rabcd\rabcd".into();
        // The fallback face has a 15 pixel baseline and line height.
        // At half scale the first two lines fit and the third needs 7.5 px.
        let found = faults(&v, &fonts, Some(&fonts));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].past, [0, 8]);
        v.widgets[0].rect[0] = 23;
        assert!(faults(&v, &fonts, Some(&fonts)).is_empty());
    }

    #[test]
    fn a_screen_of_ours_fits_and_its_drawn_out_words_say_by_how_much_not() {
        let mut view = example();
        assert_eq!(faults(&view, &SyntheticSource, None), []);
        let title = view.widget("title").expect("it has a title").clone();
        let long = view.widgets.iter_mut().find(|w| w.id == "title").unwrap();
        if let Kind::Text { text, .. } = &mut long.kind {
            *text = "W".repeat(200);
        }
        let found = faults(&view, &SyntheticSource, None);
        let Kind::Text { font, .. } = title.kind else { panic!("the title is a text") };
        let by = SyntheticSource.width(font, &"W".repeat(200)) - title.rect().width();
        let fault = found.iter().find(|f| f.piece == "title").expect("it is too long");
        assert_eq!(fault.past[0], by);
        assert!(fault.text().starts_with(&format!("{by} px too wide")), "{}", fault.text());
    }

    #[test]
    fn the_ids_and_the_drawn_out_words_take_the_place_of_the_words() {
        let was = example();
        for (say, same) in [(Say::In(Language::German), true), (Say::Stretched, false), (Say::Ids, false)] {
            let mut view = was.clone();
            say_over(&mut view, say, &SyntheticSource);
            let title = |v: &View| v.widget("title").and_then(|w| w.text().map(str::to_owned));
            assert_eq!(title(&view) == title(&was), same, "{say:?}");
            assert_eq!(view.widgets.len(), was.widgets.len());
        }
        let mut view = was;
        say_over(&mut view, Say::Ids, &SyntheticSource);
        assert_eq!(view.widget("title").and_then(|w| w.text()), Some("kit.example.title"));
    }

    #[test]
    fn a_fault_names_what_its_font_lacks() {
        let fault = Fault { piece: "title".into(), past: [0, 0], missing: "\u{958b}\u{59cb}".chars().collect() };
        assert_eq!(fault.text(), "its font has no \u{958b}\u{59cb}");
        assert!(Coverage { texts: 10, broken: 9 }.no_font());
        assert!(!Coverage { texts: 10, broken: 1 }.no_font());
        assert!(!Coverage::default().no_font(), "it has no words");
    }
}
