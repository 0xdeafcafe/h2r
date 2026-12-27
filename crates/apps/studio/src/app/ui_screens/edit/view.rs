//! The view of the kit one of our screens is on (`ui_kit::views`), the
//! options it has there and the picture in its header, as edits of its file.
//! The kit's own rules say what a screen may be: what they refuse is not
//! done.

use crate::App;
use crate::app::Pick;
use crate::app::screen_kit::ui_kit::views::{self, OptionValue, Options, Values, ViewDef};

/// `words` as a value of option `name` of `view`, which has to take it.
pub fn value_of(view: &ViewDef, name: &str, words: &str) -> Result<OptionValue, String> {
    let option = view.option(name).ok_or_else(|| {
        let has: Vec<&str> = view.options.iter().map(|o| o.name).collect();
        format!("{} has no option {name:?}: it has {}", view.name, has.join(", "))
    })?;
    let value = match option.values {
        Values::Bool => words.parse().ok().map(OptionValue::Bool),
        Values::Number { .. } => words.parse().ok().map(OptionValue::Number),
        Values::Choice(_) => None,
    };
    let value = value.unwrap_or_else(|| OptionValue::Choice(words.to_owned()));
    option.takes(&value).map_err(|why| format!("{name}: {why}"))?;
    Ok(value)
}

/// `pick` as a screen of ours, the only ones that are on a view.
fn ours(pick: &Pick) -> Result<&str, String> {
    match pick {
        Pick::Native { screen, .. } => Ok(screen),
        Pick::Retail { .. } => Err("refused: the game's own screens are on no view of the kit".to_owned()),
    }
}

impl App {
    /// Puts the screen shown on `view`, which places its pieces. Its words
    /// and its rows stay.
    pub(super) fn ui_set_view(&mut self, pick: &Pick, view: &str, options: Options) -> Result<String, String> {
        let screen = ours(pick)?;
        let of = views::named(view).ok_or_else(|| format!("there is no view {view:?}"))?;
        self.ui_screens.rest_for_edit();
        let line = self.ui_screens.edit.ours.edit_doc(screen, &format!("on the view {}", of.words), |doc| {
            *doc = doc.with_view(view, options)?;
            Ok(())
        })?;
        // What it was may not be on the view.
        self.ui_screens.edit.selected = None;
        self.ui_screens.redraw();
        Ok(line)
    }

    /// Sets an option of the view the screen shown is on, or puts it back to
    /// what the view has with none.
    pub(super) fn ui_set_option(&mut self, pick: &Pick, name: &str, value: Option<&str>) -> Result<String, String> {
        let screen = ours(pick)?;
        let on = self.ui_screens.edit.ours.doc(screen)?.view.clone();
        let on = on.as_deref().and_then(views::named).ok_or("refused: the screen is on no view. Choose one in Kit first")?;
        let value = value.map(|words| value_of(on, name, words)).transpose()?;
        let words = on.option(name).map_or(name, |o| o.words);
        let what = match &value {
            Some(value) => format!("{words}: {value}"),
            None => format!("{words} as its view has it"),
        };
        self.ui_screens.rest_for_edit();
        let line = self.ui_screens.edit.ours.edit_doc(screen, &what, |doc| {
            *doc = doc.with_option(name, value)?;
            Ok(())
        })?;
        self.ui_screens.redraw();
        Ok(line)
    }

    /// Puts `icon` in the header of the settings dialog shown.
    pub(super) fn ui_set_header(&mut self, pick: &Pick, icon: &str) -> Result<String, String> {
        let screen = ours(pick)?;
        self.ui_screens.rest_for_edit();
        let line = self.ui_screens.edit.ours.edit_doc(screen, &format!("{icon} in its header"), |doc| {
            let settings = doc.settings.as_mut().ok_or("refused: the screen is no settings dialog, so it has no header with a picture")?;
            settings.icon = Some(icon.to_owned());
            Ok(())
        })?;
        self.ui_screens.redraw();
        Ok(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_options_words_are_a_value_it_takes_or_a_refusal_that_says_which() {
        for view in views::all() {
            for option in view.options.iter().filter(|o| !o.standard.is_empty()) {
                let value = value_of(view, option.name, option.standard);
                assert_eq!(value.map(|v| v.to_string()).as_deref(), Ok(option.standard), "{} {}", view.name, option.name);
            }
            let why = value_of(view, "no-such-option", "1").unwrap_err();
            assert!(why.contains(view.name), "{why}");
        }
        let choice = views::all().iter().find_map(|v| v.options.iter().find(|o| matches!(o.values, Values::Choice(_))).map(|o| (v, o)));
        let (view, option) = choice.expect("a view has a choice");
        let why = value_of(view, option.name, "nowhere").unwrap_err();
        assert!(why.contains(&option.offers()), "{why}");
    }
}
