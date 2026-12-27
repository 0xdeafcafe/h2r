//! What the pictures of the shown map's objects lack, told in three places:
//! in words under the picture ([`super::super::picture_lacks`]), a row each
//! in Problems that opens the material, and in full in the log.

use std::collections::HashSet;

use map::TagId;

use level_objects::host::Lacks;

use crate::api::checks::Severity;
use crate::app::App;
use crate::app::art_reads::MapKey;
use crate::app::picture_lacks::{Lack, What, grouped, is_plain, words};
use crate::app::problems::{Problem, source_of};

/// The area of the rows in Problems.
pub const AREA: &str = "pictures";

/// How many objects have rows, the last pictured last.
const OBJECTS: usize = 16;

/// What was told of the pictures of one map.
#[derive(Default)]
pub(super) struct Told {
    map: Option<MapKey>,
    rows: Vec<(TagId, Vec<Problem>)>,
    /// The lines the log has.
    logged: HashSet<String>,
}

impl App {
    /// The picture of `object` lacks `lacks`, and nothing else: lists it in
    /// Problems and logs it. Gives it in words.
    pub(crate) fn tell_lacks(&mut self, object: TagId, lacks: &[Lack]) -> Vec<String> {
        self.told_of_this_map();
        for lack in lacks {
            self.log_raw(&lack.text);
        }
        let rows = self.lack_rows(object, lacks);
        let told = &mut self.object_pictures.told.rows;
        let had = told.iter().position(|(of, _)| *of == object).map(|at| told.remove(at).1);
        if !rows.is_empty() {
            told.push((object, rows.clone()));
            let over = told.len().saturating_sub(OBJECTS);
            told.drain(..over);
        }
        if had.unwrap_or_default() != rows {
            let rows = self.picture_rows();
            self.problems.replace_rows(AREA, rows);
        }
        self.lack_words(lacks)
    }

    /// Logs why a picture is refused in full, when a screen has other words
    /// for it.
    pub(crate) fn log_refused(&mut self, why: &str) {
        self.told_of_this_map();
        if !is_plain(why) {
            self.log_raw(why);
        }
    }

    /// The rows of the shown map's pictures.
    pub(crate) fn picture_rows(&self) -> Vec<Problem> {
        let told = &self.object_pictures.told;
        if told.map != Some(self.art_map()) {
            return Vec::new();
        }
        told.rows.iter().flat_map(|(_, rows)| rows.iter().cloned()).collect()
    }

    /// Lets go what was told of a map that is not shown any more.
    pub(crate) fn told_of_this_map(&mut self) {
        let map = Some(self.art_map());
        if self.object_pictures.told.map != map {
            let last = std::mem::replace(&mut self.object_pictures.told, Told { map, ..Told::default() });
            if !last.rows.is_empty() {
                self.problems.replace_rows(AREA, Vec::new());
            }
        }
    }

    /// `text` in the log, once a map.
    fn log_raw(&mut self, text: &str) {
        if self.object_pictures.told.logged.insert(text.to_owned()) {
            self.log_debug(format!("object picture: {text}"));
        }
    }

    /// A row for each of `lacks`, a layer each. It opens the material, the
    /// painted picture, or the object where neither is known.
    fn lack_rows(&self, object: TagId, lacks: &[Lack]) -> Vec<Problem> {
        let target = self.leaf_of(object).unwrap_or_else(|| "an object".to_owned());
        let name = |tag| self.leaf_of(tag);
        let mut rows = Vec::new();
        for (what, count) in grouped(lacks) {
            let layer = matches!(what, What::Objects(Lacks::Layer { .. }));
            let tag = match what {
                What::Objects(Lacks::Layer { shader, .. } | Lacks::Material { shader } | Lacks::Light { shader }) => shader,
                What::Paint(Some(bitmap)) => bitmap,
                _ => object,
            };
            let asset = self.shown_tags().tag(tag).map(|t| format!("tag:{}:{}", ::tags::defs::fourcc_text(t.group), t.name));
            let one = [Lack::new(what, "")];
            let message = words(&one, name).pop().unwrap_or_default();
            let times = if layer { count } else { 1 };
            for n in 1..=times {
                let of = if layer && count > 1 { format!(" ({n} of {count})") } else { String::new() };
                rows.push(Problem {
                    source: source_of(AREA),
                    area: AREA.to_owned(),
                    code: if layer { "picture.layer" } else { "picture.left_out" }.to_owned(),
                    severity: Severity::Note,
                    message: format!("In the picture of {target}, {message}{of}"),
                    target: target.clone(),
                    path: None,
                    asset: asset.clone(),
                    tool: None,
                    field: None,
                    at: None,
                });
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::picture_lacks::tests::{HEADLIGHTS, pass};

    /// Each layer has a row, the log has each in full once, and a picture
    /// that lacks nothing any more takes its rows away.
    #[test]
    fn a_picture_that_lacks_layers_has_a_row_for_each() {
        let mut app = App::new();
        let object = TagId(0xe000_0001);
        let lacks = [pass(HEADLIGHTS, 108, 0), pass(HEADLIGHTS, 108, 1), pass(HEADLIGHTS, 109, 1)];
        // No map is open, so nothing has a name.
        assert_eq!(app.tell_lacks(object, &lacks), ["2 moving layers of a material are not drawn"]);
        let messages: Vec<_> = app.problems.rows.iter().map(|p| p.message.clone()).collect();
        let row = |n| format!("In the picture of an object, 1 moving layer of a material is not drawn ({n} of 2)");
        assert_eq!(messages, [row(1), row(2)]);
        assert!(messages.iter().all(|m| is_plain(m)) && app.problems.badge().0 == 0, "a note is no fault of the map's");

        let logged = |app: &App| app.log().iter().filter(|l| l.debug && l.status.text().contains("ObjectAnimation")).count();
        assert_eq!(logged(&app), 3);
        app.tell_lacks(object, &lacks);
        assert_eq!(logged(&app), 3, "once");

        app.refresh_problems_over(Some("check"), &[]);
        assert_eq!(app.picture_rows().len(), 2, "a check keeps them");
        assert_eq!(app.problems.rows.iter().filter(|p| p.area == AREA).count(), 2);
        assert!(app.tell_lacks(object, &[]).is_empty());
        assert!(app.problems.rows.iter().all(|p| p.area != AREA));
    }
}
