//! Many colours of a tag or of the level, and the level's pictures, changed
//! together: the sheet they are on, what each is made while the bars move,
//! and the one step of Undo they end as.
//!
//! The kit's `colour::many` has the bars and says what each is to be. A
//! colour is written as it moves, all in one run; a picture only gets a
//! draft ([`super::pictures`]), which is kept or let go at the end.

use std::collections::BTreeMap;

use bitmap_edit::{Ramp, Recolour, Tint};
use map::TagId;

use super::found::{self, Found, Place};
use super::pictures::{Kind, Stage, Worn};
use super::{RUNS, Whose};
use crate::app::edit_target::TagsOf;
use crate::app::tag_doc::ManyWrites;
use crate::app::{App, TagAction, tag_api};
use crate::ui::kit::colour::Colour;
use crate::ui::kit::colour::many::{self, Item, Scope, Shift, Stuff, Told, Toward};
use crate::ui::kit::colour::swatches::Source;

/// Each colour's key and what it is to be, and those to be as they were.
type Colours = (Vec<(String, Colour)>, Vec<String>);

/// Colours being changed together.
pub(super) struct Many {
    run: u64,
    items: Vec<Found>,
    of: TagsOf,
    /// The map the tags are of, and which load of it.
    map: (Option<String>, Option<u64>),
    /// Some of them are the level's own sky's or water's, so all are in the
    /// step of the level's documents.
    pub(super) docs: bool,
    label: String,
    /// They are the level's, with its pictures: the World has the panes.
    pub(super) level: bool,
    /// The pictures are on the sheet.
    pictured: bool,
    /// What was written last: pictures that change alone write nothing.
    wrote: Option<Colours>,
    /// The number of the step the writes made.
    step: Option<u64>,
}

/// `shift` as a picture keeps it. Warmth and strength are a light's.
pub(crate) fn recolour_of(shift: &Shift) -> Recolour {
    let Shift { hue, saturation, brightness, toward, ramp, .. } = shift;
    let tint = Tint { colour: toward.colour, how_far: toward.how_far, keep_brightness: toward.keep_brightness };
    Recolour {
        hue: *hue,
        richness: *saturation,
        light: *brightness,
        tint: (toward.how_far > 0.0).then_some(tint),
        gradient: (ramp.how_far > 0.0 && !ramp.stops.is_empty()).then(|| Ramp { stops: ramp.stops.clone(), how_far: ramp.how_far }),
    }
}

/// The bars that make `how`.
pub(crate) fn shift_of(how: &Recolour) -> Shift {
    let toward = how.tint.map_or_else(Toward::default, |t| Toward { colour: t.colour, how_far: t.how_far, keep_brightness: t.keep_brightness });
    let ramp = how.gradient.as_ref().map_or_else(many::Ramp::default, |g| many::Ramp { stops: g.stops.clone(), how_far: g.how_far });
    Shift { hue: how.hue, saturation: how.richness, brightness: how.light, toward, ramp, ..Shift::default() }
}

/// Whether a name tells a team apart: `mp_sphere_red`.
fn of_a_team(name: &str) -> bool {
    name.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w.eq_ignore_ascii_case("red") || w.eq_ignore_ascii_case("blue"))
}

/// A picture's key on the sheet: the colours have numbers.
fn picture_key(tag: TagId) -> String {
    format!("p{}", tag.0)
}

/// The picture a key of the sheet is of.
pub(crate) fn picture_of(key: &str) -> Option<TagId> {
    key.strip_prefix('p')?.parse().ok().map(TagId)
}

/// How much of the level a picture covers, in words.
pub(crate) fn covers(share: Option<f32>) -> String {
    match share {
        None => "Plants".into(),
        Some(s) if s < 0.01 => "Under 1% of the level".into(),
        Some(s) => format!("{:.0}% of the level", s * 100.0),
    }
}

fn picture_item(w: &Worn, kept: Option<Recolour>, off: Option<String>) -> Item {
    let [r, g, b] = w.colour.map(|v| f32::from(v) / 255.0);
    let note = match w.on.len() {
        0 | 1 => covers(w.share),
        n => format!("{}, on {n} materials", covers(w.share)),
    };
    Item {
        key: picture_key(w.tag),
        name: w.name(),
        group: w.kind.name().to_owned(),
        note,
        colour: Colour::plain([r, g, b]),
        most: 1.0,
        picture: true,
        // A cliff of red rock is no team's.
        stuff: match w.kind {
            Kind::Ground => Stuff::Ground,
            Kind::Rock => Stuff::Rock,
            Kind::Bark => Stuff::Bark,
            Kind::Leaves => Stuff::Leaves,
            Kind::Built | Kind::Prop => Stuff::Made,
        },
        size: w.size,
        tones: Some(w.tones.clone()),
        team: matches!(w.kind, Kind::Prop | Kind::Built) && of_a_team(&w.name()),
        kept: kept.map(|how| shift_of(&how)),
        off,
    }
}

impl App {
    /// Opens the pane that changes all the colours of a source together.
    pub(crate) fn colours_many(&mut self, source: Source) -> Result<(), String> {
        match source {
            Source::Tag => {
                let tag = self.front_tag_doc().ok_or("Open a tag to change its colours")?;
                let (of, items) = self.colours_of(Whose::Tag(tag));
                let title = format!("Colours of {}", tag_api::display_name(self.shown_tags(), tag));
                self.colours_sheet(&title, of, items, false)
            }
            Source::Level => self.colours_level(1),
            _ => Err("Only a tag's colours and a level's are changed together".into()),
        }
    }

    /// Opens the level's with its pictures ticked: what a level's Textures
    /// row does.
    pub(crate) fn level_textures(&mut self) -> Result<(), String> {
        self.colours_level(1)?;
        many::for_textures();
        Ok(())
    }

    /// The level's, or with `scope` 0 those of the thing selected in it.
    fn colours_level(&mut self, scope: usize) -> Result<(), String> {
        if !self.session.is_open() {
            return Err("Open a level to change its colours".into());
        }
        let picked = self.colours_picked();
        let items = match (scope, &picked) {
            (0, Ok(tag)) => found::of_tag(&self.tags, *tag),
            (0, Err(why)) => return Err((*why).into()),
            _ => found::of_level(self),
        };
        if scope == 0 && items.is_empty() {
            return Err("What is selected has no colours of its own".into());
        }
        self.colours_sheet("Colours of this level", TagsOf::Open, items, true)?;
        let scopes = vec![
            Scope { words: "What is picked", does: "The colours of the thing selected in the level", off: picked.err().map(str::to_owned) },
            Scope { words: "This level", does: "Its sky, water, fog, lights and pictures", off: None },
        ];
        many::scoped(scopes, scope);
        if scope == 1 {
            self.pictures_again();
        } else if let Some(m) = &mut self.colours.many {
            m.pictured = true;
        }
        Ok(())
    }

    /// The tag of the one thing selected in the level.
    fn colours_picked(&self) -> Result<TagId, &'static str> {
        let &[(kind, index)] = self.session.selection().as_slice() else { return Err("Select one thing in the level first") };
        let at = self.session.markers().iter().find(|m| m.block == kind && m.index == index);
        at.and_then(|m| m.object).ok_or("What is selected has no colours of its own")
    }

    fn colours_sheet(&mut self, title: &str, of: TagsOf, items: Vec<Found>, level: bool) -> Result<(), String> {
        // A level may have pictures alone.
        if items.is_empty() && !level {
            return Err("It has no colours".into());
        }
        if many::is_open() && many::changed() {
            return Err("Keep the colours you are changing, or put them back, first".into());
        }
        let notes = self.colour_notes(of, &items);
        let shown = items.iter().zip(notes).enumerate().map(|(n, (f, note))| Item {
            key: n.to_string(),
            name: f.name.clone(),
            group: f.group.clone(),
            team: of_a_team(&f.name),
            note,
            colour: f.colour,
            most: f.most,
            ..Item::default()
        });
        let shown = shown.collect();
        // Those put back are no step of Undo.
        self.colours_many_back()?;
        many::open(title, shown);
        self.colours_begin(of, items);
        if let Some(m) = &mut self.colours.many {
            m.level = level;
        }
        self.colours.compare = Default::default();
        Ok(())
    }

    /// Which tag each is in, and how many things in the level have it.
    fn colour_notes(&self, of: TagsOf, items: &[Found]) -> Vec<String> {
        let mut stands: BTreeMap<u32, usize> = BTreeMap::new();
        if of == TagsOf::Open {
            for object in self.session.markers().iter().filter_map(|m| m.object) {
                *stands.entry(object.0).or_default() += 1;
            }
        }
        let doc = self.tags_of(of);
        let note = |f: &Found| match &f.place {
            Place::Field { tag, .. } | Place::Stop { tag, .. } => {
                let name = doc.tag(*tag).map(|t| t.name.clone()).unwrap_or_default();
                match stands.get(&tag.0) {
                    Some(1) => format!("{name}, once in the level"),
                    Some(n) => format!("{name}, {n} times in the level"),
                    None => name,
                }
            }
            _ => "The level's own".into(),
        };
        items.iter().map(note).collect()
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
        let docs = items.iter().any(|f| !matches!(f.place, Place::Field { .. } | Place::Stop { .. }));
        self.colours.many = Some(Many {
            run: RUNS | self.colours.runs,
            items,
            of,
            map: self.colours_map(of),
            docs,
            label: "change colours together".into(),
            level: false,
            pictured: false,
            wrote: None,
            step: None,
        });
    }

    fn colours_map(&self, of: TagsOf) -> (Option<String>, Option<u64>) {
        match of {
            TagsOf::Browsed => (self.browsing().map(str::to_owned), None),
            TagsOf::Open => (self.session.map_name().map(str::to_owned), self.tags.for_rev),
        }
    }

    /// Whether the level's colours are being changed: the World has the
    /// panes, and shows the picture that follows them.
    pub(crate) fn level_colours_open(&self) -> bool {
        many::is_open() && self.colours.many.as_ref().is_some_and(|m| m.level)
    }

    /// What was told since the last frame. Whether it was anything.
    pub(super) fn colours_follow_many(&mut self) {
        let told = many::told();
        let Some(m) = &self.colours.many else { return };
        if self.colours_map(m.of) != m.map {
            many::close();
            self.colours_end();
            return;
        }
        for told in told {
            // Nothing is told to a level that is showing what it was.
            self.colours_compare_leave();
            self.colours.compare.told();
            let done = match told {
                Told::Now { to, back, pictures } => {
                    let draft: Vec<_> = pictures.iter().filter_map(|(key, shift)| Some((picture_of(key)?, recolour_of(shift)))).collect();
                    self.pictures_draft(draft);
                    self.colours_many_now((to, back))
                }
                Told::Keep => self.colours_many_keep(),
                Told::Back => {
                    let done = self.colours_many_back();
                    self.colours_end();
                    done
                }
                Told::Scope(n) => self.colours_level(n),
                Told::Flash(key) => {
                    if let Some(tag) = picture_of(&key) {
                        self.pictures_flash(tag);
                    }
                    Ok(())
                }
            };
            if let Err(why) = done {
                self.error(why);
            }
        }
        if !many::is_open() {
            self.colours_end();
        }
        self.colours_picture_items();
        self.colours_compare();
    }

    /// Nothing is changed together any more.
    fn colours_end(&mut self) {
        self.colours.many = None;
        self.colours.compare = Default::default();
        self.pictures_draft([]);
    }

    /// The level's pictures go on the sheet once they are read.
    fn colours_picture_items(&mut self) {
        if !self.colours.many.as_ref().is_some_and(|m| m.level && !m.pictured) {
            return;
        }
        match self.colours.pictures.stage() {
            Stage::Unread => return many::waits(None),
            Stage::Reading => return many::waits(Some("Reading the level's pictures".into())),
            Stage::Failed(why) => many::waits(Some(why.clone())),
            Stage::Read => {
                let all = self.colours.pictures.all();
                let tags: Vec<TagId> = all.iter().map(|w| w.tag).collect();
                let off = self.recolours_off(&tags);
                let kept: BTreeMap<u32, Recolour> = self.recolours_kept().into_iter().map(|(tag, how)| (tag.0, how)).collect();
                let mut items: Vec<(Kind, Item)> =
                    all.iter().zip(off).map(|(w, off)| (w.kind, picture_item(w, kept.get(&w.tag.0).cloned(), off))).collect();
                items.sort_by_key(|(kind, _)| *kind);
                many::waits(None);
                many::add(items.into_iter().map(|(_, item)| item).collect());
            }
        }
        if let Some(m) = &mut self.colours.many {
            m.pictured = true;
        }
    }

    /// The colours and the pictures stay, as one step of Undo.
    fn colours_many_keep(&mut self) -> Result<(), String> {
        let newest = self.map_newest();
        let step = self.colours.many.as_ref().and_then(|m| m.step).filter(|step| newest == Some(*step));
        let said = self.pictures_keep(step);
        self.colours_end();
        for words in said? {
            self.info(words);
        }
        Ok(())
    }

    /// Makes `to` the colours beside them, and those in `back` what they
    /// were.
    fn colours_many_now(&mut self, now: Colours) -> Result<(), String> {
        let Some(mut m) = self.colours.many.take() else { return Ok(()) };
        if m.wrote.as_ref() == Some(&now) {
            self.colours.many = Some(m);
            return Ok(());
        }
        let item = |key: &str| key.parse::<usize>().ok().and_then(|n| m.items.get(n));
        let mut all: Vec<(&Found, Colour)> = now.0.iter().filter_map(|(key, c)| Some((item(key)?, *c))).collect();
        all.extend(now.1.iter().filter_map(|key| item(key).map(|f| (f, f.colour))));
        let before = self.map_newest();
        let done = self.colours_write(&m, &all);
        let after = self.map_newest();
        if after != before {
            m.step = after;
        }
        if done.is_ok() {
            m.wrote = Some(now);
        }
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

    /// All of them as they were, for as long as [`Self::colours_again`] is
    /// not called: the pictures' draft waits.
    pub(super) fn colours_hide(&mut self) -> Result<Option<Hidden>, String> {
        let Some(m) = &self.colours.many else { return Ok(None) };
        let wrote = m.wrote.clone();
        self.colours.pictures.hide(true);
        if let Some((to, back)) = &wrote {
            let all = to.iter().map(|(key, _)| key.clone()).chain(back.iter().cloned()).collect();
            self.colours_many_now((Vec::new(), all))?;
        }
        Ok(Some(Hidden(wrote)))
    }

    /// The colours as they are to be, after [`Self::colours_hide`].
    pub(super) fn colours_again(&mut self, hidden: Hidden) -> Result<(), String> {
        self.colours.pictures.hide(false);
        hidden.0.map_or(Ok(()), |wrote| self.colours_many_now(wrote))
    }

    /// All of them as they were, with no step of Undo where nothing was done
    /// since.
    fn colours_many_back(&mut self) -> Result<(), String> {
        self.pictures_draft([]);
        let Some(m) = self.colours.many.take() else { return Ok(()) };
        if m.wrote.is_none() {
            return Ok(());
        }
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
    pub(crate) fn colours_shift(&mut self, whose: Whose, which: Option<&[usize]>, shift: &Shift) -> Result<usize, String> {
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
        let (before, many) = (self.log_mark(), to.len());
        self.colours_begin(of, items);
        let done = self.colours_many_now((to, Vec::new()));
        self.colours.many = None;
        done?;
        // A tag that does not take it says so in the log.
        match self.logged_since(before).into_iter().find(|(is_error, _)| *is_error) {
            Some((_, why)) => Err(why),
            None => Ok(many),
        }
    }
}

/// The colours that were written before they were put away for a moment.
pub(super) struct Hidden(Option<Colours>);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::colour::parse_hex;

    /// The sheet says what a picture's colour comes to and the pixels are
    /// made by the recipe: they are the same colour.
    #[test]
    fn a_colour_on_the_sheet_and_a_pixel_come_out_the_same() {
        let [dusk, orange] = ["#23304f", "#e0703a"].map(|hex| parse_hex(hex).map(|[r, g, b, _]| [r, g, b]).unwrap());
        let toward = |keep_brightness| Shift { toward: Toward { colour: orange, how_far: 0.7, keep_brightness }, ..Shift::default() };
        let laid = Shift { ramp: many::Ramp { stops: vec![(0.0, dusk), (1.0, orange)], how_far: 0.8 }, ..Shift::default() };
        let turned = Shift { hue: 75.0, saturation: -0.4, ..Shift::default() };
        for c in [[0.2, 0.4, 0.7], [0.9, 0.85, 0.6], [0.05, 0.02, 0.0], [0.5; 3]] {
            for shift in [&toward(true), &laid, &turned] {
                let (sheet, pixel) = (shift.of(Colour::plain(c), 1.0).shown, recolour_of(shift).of(c));
                assert!(sheet.iter().zip(pixel).all(|(a, b)| (a - b).abs() < 2e-3), "{c:?} with {shift:?}: {sheet:?}, {pixel:?}");
            }
        }
    }

    #[test]
    fn a_recipe_is_the_bars_that_made_it() {
        let shift = Shift {
            hue: 30.0,
            saturation: -0.2,
            brightness: 0.1,
            toward: Toward { colour: [0.5, 0.25, 0.0], how_far: 0.5, keep_brightness: false },
            ramp: many::Ramp { stops: vec![(0.0, [0.0; 3]), (1.0, [1.0; 3])], how_far: 0.25 },
            ..Shift::default()
        };
        assert_eq!(shift_of(&recolour_of(&shift)), shift);
        assert!(recolour_of(&Shift { warmth: 0.5, strength: 2.0, ..Shift::default() }).is_nothing(), "those are a light's");
    }

    #[test]
    fn a_team_is_told_by_a_word_and_not_by_letters() {
        assert!(of_a_team("mp_sphere_red") && of_a_team("base Blue, stop 2"));
        assert!(!of_a_team("redwood_bark") && !of_a_team("coloured glass"));
    }

    #[test]
    fn a_picture_s_key_is_no_colour_s() {
        assert_eq!(picture_of(&picture_key(TagId(0xE174_0012))), Some(TagId(0xE174_0012)));
        assert_eq!(picture_of("12"), None);
        assert!(picture_key(TagId(5)).parse::<usize>().is_err());
    }

    #[test]
    fn how_much_of_the_level_is_in_words() {
        assert_eq!([Some(0.314), Some(0.004), None].map(covers), ["31% of the level", "Under 1% of the level", "Plants"]);
    }
}
