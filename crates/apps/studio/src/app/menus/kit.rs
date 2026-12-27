//! Where an icon of the catalogue goes on what is picked
//! (docs/apps/studio/design/hud-ui.md, "Icons"), and why it does not where it
//! can't. On a screen of ours the kit's own rules say; on one of the game's
//! and on a HUD it takes the place of the picture of the piece picked, as one
//! undo step.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::Front;
use crate::app::map_pack::Picture;
use crate::app::pieces::{Sort, key_of};
use crate::app::screen_kit::ui_kit::dialog;
use crate::app::screen_kit::ui_kit::icons::{self, Art, Icon};
use crate::app::screen_kit::ui_kit::preview::retail_block;
use crate::app::tag_doc::ManyWrites;
use crate::app::ui_screens::edit::EditAction;
use crate::app::{Action, App, TagAction, tag_api};

/// The steps this makes, apart from those of others.
const RUNS: u64 = 1 << 58;
/// What a frame may spend reading them.
const BUDGET: Duration = Duration::from_millis(6);

/// Where an icon goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconTo {
    /// The header of a settings dialog of ours.
    Header,
    /// This piece, which draws it in place of its picture.
    Piece(String),
    /// The end of the words of this piece.
    Text(String),
}

impl IconTo {
    /// What is said of it as it is about to be put there.
    pub fn does(&self) -> &'static str {
        match self {
            Self::Header => "Puts it in the dialog's header",
            Self::Piece(_) => "The piece draws it in place of its picture",
            Self::Text(_) => "Puts it at the end of the text",
        }
    }
}

/// Whether the header of a settings dialog shows `icon`.
pub fn in_header(icon: &Icon) -> bool {
    dialog::icon::check(&icon.name).is_ok()
}

fn on_ours(app: &mut App, screen: &str, icon: &Icon, piece: Option<&str>) -> Result<IconTo, String> {
    let doc = app.ui_screens.edit.ours.doc(screen)?;
    if matches!(icon.art, Art::Glyph(_)) {
        let id = piece.ok_or("Pick a text first. This is a character of the game's font, and goes into words")?;
        let words = doc.widget(id).and_then(|w| w.text.as_deref());
        return words.map(|_| IconTo::Text(id.to_owned())).ok_or_else(|| "The piece picked has no words in its file to put it in. Pick a text".to_owned());
    }
    if doc.settings.is_none() {
        return Err("On a screen of ours a picture goes in the header of a settings dialog, which this is not".to_owned());
    }
    if !in_header(icon) {
        return Err("A dialog's header shows the pictures of game types and settings. Turn on Fits the header to see them".to_owned());
    }
    Ok(IconTo::Header)
}

/// What the Kit pane is asked to show: its icons or its views, and which.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub icons: bool,
    pub name: Option<String>,
}

impl App {
    /// Where `icon` goes on `front`, `piece` the one picked on it.
    pub fn menus_icon_to(&mut self, front: Option<&Front>, piece: Option<&str>, icon: &Icon) -> Result<IconTo, String> {
        let front = front.ok_or("Pick a screen or a HUD first")?;
        if let Some(why) = self.flat_refusal(front) {
            return Err(why);
        }
        match front {
            Front::Ours(screen) => return on_ours(self, screen, icon, piece),
            Front::Package(_) => return Err("A HUD of a package draws the pictures its file has. Properties lists them".to_owned()),
            Front::Parts => return Err("This has no pieces to put it on".to_owned()),
            Front::Menu(_) | Front::Hud(_) => {}
        }
        if self.menus_open().as_ref() != Some(front) {
            return Err("Open it first, to change its pieces".to_owned());
        }
        let Art::Picture { tag, .. } = &icon.art else {
            return Err("Its words are strings. Type this into one in Strings".to_owned());
        };
        let id = piece.ok_or("Pick the piece that will draw it first")?;
        let pieces = self.pieces(front).ok_or("It is still being read")?;
        let on = pieces.iter().find(|p| p.id == id).ok_or("Pick the piece that will draw it first")?;
        if on.sort != Sort::Picture {
            return Err("The piece picked is no picture. Pick one".to_owned());
        }
        if tag_api::find_tag(self.shown_tags(), &format!("bitm:{tag}")).is_none() {
            return Err(format!("The map that is open does not have it. It is for: {}", icon.place.words().to_lowercase()));
        }
        Ok(IconTo::Piece(id.to_owned()))
    }

    /// The names of the icons that go on `front`, `piece` the one picked on
    /// it.
    pub fn menus_icons_for(&mut self, front: Option<&Front>, piece: Option<&str>) -> HashSet<&'static str> {
        let of_map = matches!(front, Some(Front::Menu(_) | Front::Hud(_)));
        let there: HashSet<String> = if of_map { self.shown_tags().tags().iter().filter(|t| &t.group.0 == b"bitm").map(|t| t.name.clone()).collect() } else { HashSet::new() };
        // Of a map, what goes for one picture it has goes for all of them.
        let mut goes = None;
        let mut fits = |icon: &'static Icon| match &icon.art {
            Art::Picture { tag, .. } if of_map => there.contains(tag) && *goes.get_or_insert_with(|| self.menus_icon_to(front, piece, icon).is_ok()),
            _ => self.menus_icon_to(front, piece, icon).is_ok(),
        };
        icons::all().iter().filter(|icon| fits(*icon)).map(|icon| icon.name.as_str()).collect()
    }

    /// Puts icon `name` on `front`, on `piece` where it goes on one. What was
    /// done with it.
    pub(crate) fn menus_use_icon(&mut self, front: &Front, piece: Option<&str>, name: &str) -> Result<(), String> {
        let icon = icons::named(name).ok_or_else(|| format!("there is no icon {name:?}"))?;
        match self.menus_icon_to(Some(front), piece, icon)? {
            IconTo::Header => self.dispatch(Action::UiEdit(EditAction::SetHeader { icon: icon.name.clone() })),
            IconTo::Text(id) => {
                let Art::Glyph(c) = icon.art else { return Err("it is no character".to_owned()) };
                let widget = self.ui_screens.edit_widget(&id)?;
                let text = format!("{}{c}", widget.text().unwrap_or_default());
                self.dispatch(Action::UiEdit(EditAction::SetText { id, text }));
            }
            IconTo::Piece(id) => {
                let action = self.icon_writes(front, &id, icon)?;
                self.dispatch(Action::Tag(action));
                self.dispatch(Action::Tag(TagAction::Seal));
            }
        }
        Ok(())
    }

    /// The writes that make piece `id` of the menu or HUD open draw `icon`:
    /// its bitmap, and which image of it.
    fn icon_writes(&mut self, front: &Front, id: &str, icon: &Icon) -> Result<TagAction, String> {
        let Art::Picture { tag: bitmap, image } = &icon.art else { return Err("it is no picture".to_owned()) };
        let (class, name) = match front {
            Front::Menu(tag) => ("wgit", tag),
            Front::Hud(tag) => ("nhdt", tag),
            _ => return Err("it is of no map".to_owned()),
        };
        let tag = tag_api::find_tag(self.shown_tags(), &format!("{class}:{name}")).ok_or("the map that is open does not have it")?;
        let (base, images, to): (String, &[&str], i64) = if class == "wgit" {
            let (list, index) = retail_block(0, id)?;
            (format!("{list}[{index}]"), &["image"], i64::from(*image))
        } else {
            let key = key_of(id).ok_or("it has no such piece")?;
            let of = tag_api::find_tag(self.shown_tags(), &format!("bitm:{bitmap}")).ok_or("the map that is open does not have it")?;
            // A HUD names a sequence of its bitmap, in each shape.
            let n = self.bitmap_sequence(of, usize::try_from(*image).unwrap_or(0))?;
            (format!("bitmap_widgets[{}]", key.index), &["sequence_full", "sequence_half", "sequence_quarter"], i64::from(n))
        };
        let mut fields = vec![(format!("{base}.bitmap"), json!(format!("bitm:{bitmap}")))];
        fields.extend(images.iter().map(|field| (format!("{base}.{field}"), json!(to))));
        let mut writes = Vec::new();
        for (path, value) in &fields {
            match tag_api::set_field(self.shown_tags(), tag, path, value)? {
                TagAction::Write(write) => writes.push((write.tag, write.address, write.bytes)),
                _ => return Err(format!("{path} is not a plain field")),
            }
        }
        self.menus.icons_put += 1;
        Ok(TagAction::WriteMany(ManyWrites { label: format!("{} on {id}", icon.words), run: RUNS + self.menus.icons_put, writes }))
    }

    /// The picture of `icon`, once [`Self::menus_draw_icons`] has read it:
    /// the menu's map has it, or the level that is open. `None` in it: there
    /// is none, as of a character, which the font has.
    pub fn menus_icon(&self, icon: &Icon) -> Option<Option<Arc<Picture>>> {
        match self.ui_screens.icon(&icon.name)? {
            Some(picture) => Some(Some(picture)),
            None => match self.menus.level_icons.get(&icon.name) {
                Some((of, picture)) if *of == self.shown_tags().tags().len() => Some(picture.clone()),
                _ if matches!(icon.art, Art::Glyph(_)) => Some(None),
                _ => None,
            },
        }
    }

    /// Reads the pictures of `wanted` that are not there, a few a frame.
    pub fn menus_draw_icons(&mut self, wanted: &[&Icon]) {
        self.ui_screens.draw_icons(wanted, BUDGET);
        let of = self.shown_tags().tags().len();
        // One of the level's a frame: each opens its map.
        for icon in wanted {
            let Art::Picture { tag, image } = &icon.art else { continue };
            if self.ui_screens.icon(&icon.name) != Some(None) || self.menus.level_icons.get(&icon.name).is_some_and(|(at, _)| *at == of) {
                continue;
            }
            let id = tag_api::find_tag(self.shown_tags(), &format!("bitm:{tag}"));
            let read = id.map(|id| {
                let image = usize::try_from(*image).unwrap_or(0);
                self.disc().read(("an icon of the level", (u64::from(id.0) << 16) | image as u64), || self.bitmap_picture(id, image))
            });
            if matches!(&read, Some(Err(why)) if crate::app::art_reads::is_reading(why)) {
                return;
            }
            let opened = read.is_some();
            self.menus.level_icons.insert(icon.name.clone(), (of, read.and_then(Result::ok).map(Arc::new)));
            if opened {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Pick;
    use crate::app::screen_kit::ui_kit::data;
    use crate::app::screen_kit::ui_kit::views::{self, Options};
    use crate::app::ui_screens::UiScreens;

    fn on(screen: &str) -> (App, Front) {
        let mut app = App::new();
        app.ui_screens.edit.ours.set_checkout(None);
        let states = UiScreens::tree().into_iter().find(|(n, _)| *n == screen).unwrap().1;
        app.dispatch(Action::UiPick(Pick::Native { screen: screen.into(), state: states[0].clone() }));
        (app, Front::Ours(screen.to_owned()))
    }

    /// A screen of ours that has `is`.
    fn screen(is: impl Fn(&data::ScreenDoc) -> bool) -> String {
        let all = UiScreens::tree();
        all.iter().find(|(n, _)| data::screen(n).is_some_and(|d| is(&d))).map(|(n, _)| (*n).to_owned()).expect("a screen has it")
    }

    #[test]
    fn an_icon_goes_in_the_header_of_a_settings_dialog_in_one_step() {
        let name = screen(|d| d.settings.as_ref().is_some_and(|s| s.icon.is_some()));
        let (mut app, front) = on(&name);
        let was = app.ui_screens.edit.ours.doc(&name).unwrap().settings.clone().unwrap().icon;
        let icon = icons::all().iter().find(|i| in_header(i) && Some(&i.name) != was.as_ref()).unwrap();
        assert_eq!(app.menus_icon_to(Some(&front), None, icon), Ok(IconTo::Header));
        app.menus_use_icon(&front, None, &icon.name).unwrap();
        let now = |app: &mut App| app.ui_screens.edit.ours.doc(&name).unwrap().settings.clone().unwrap().icon;
        assert_eq!(now(&mut app).as_ref(), Some(&icon.name));
        app.ui_screens.edit.ours.undo().unwrap();
        assert_eq!(now(&mut app), was);
        let other = icons::all().iter().find(|i| matches!(i.art, Art::Picture { .. }) && !in_header(i)).unwrap();
        assert!(app.menus_icon_to(Some(&front), None, other).unwrap_err().contains("header"));
    }

    #[test]
    fn an_icon_that_goes_nowhere_says_why() {
        let (mut app, front) = on("kit.example");
        let picture = icons::all().iter().find(|i| matches!(i.art, Art::Picture { .. })).unwrap();
        let glyph = icons::all().iter().find(|i| matches!(i.art, Art::Glyph(_))).unwrap();
        assert!(app.menus_icon_to(None, None, picture).unwrap_err().contains("Pick"));
        assert!(app.menus_icon_to(Some(&front), None, picture).unwrap_err().contains("settings dialog"));
        assert!(app.menus_icon_to(Some(&front), None, glyph).unwrap_err().contains("Pick a text"));
        assert_eq!(app.menus_icon_to(Some(&front), Some("title"), glyph), Ok(IconTo::Text("title".to_owned())));
        let Art::Glyph(c) = glyph.art else { unreachable!() };
        app.menus_use_icon(&front, Some("title"), &glyph.name).unwrap();
        assert!(app.ui_screens.edit_widget("title").unwrap().text().unwrap().ends_with(c));
    }

    #[test]
    fn a_screen_is_put_on_a_view_and_its_option_changed_each_in_one_step() {
        let name = views::named("list").unwrap().page;
        let (mut app, _) = on(name);
        let doc = |app: &mut App| app.ui_screens.edit.ours.doc(name).unwrap().clone();
        let was = doc(&mut app);
        let place = |doc: &data::ScreenDoc| doc.options.get("place").map(ToString::to_string);
        let to = if place(&was).as_deref() == Some("right") { "left" } else { "right" };
        app.dispatch(Action::UiEdit(EditAction::SetOption { name: "place".into(), value: Some(to.into()) }));
        assert_eq!(place(&doc(&mut app)).as_deref(), Some(to));
        app.dispatch(Action::UiEdit(EditAction::SetOption { name: "place".into(), value: None }));
        assert_eq!(place(&doc(&mut app)), None);
        app.ui_screens.edit.ours.undo().unwrap();
        app.ui_screens.edit.ours.undo().unwrap();
        assert_eq!(doc(&mut app), was);
        app.dispatch(Action::UiEdit(EditAction::SetView { view: "list".into(), options: Options::new() }));
        assert!(doc(&mut app).options.is_empty());
        app.dispatch(Action::UiEdit(EditAction::SetView { view: "no-such-view".into(), options: Options::new() }));
        assert_eq!(doc(&mut app).view.as_deref(), Some("list"), "what is refused changes nothing");
    }
}
