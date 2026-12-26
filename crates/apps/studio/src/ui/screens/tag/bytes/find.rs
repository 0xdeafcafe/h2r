//! **Find bytes** in the bar: what is typed is looked for through the whole
//! tag as it is typed, as bytes, text or a value. Return and the arrows walk
//! what was found, which is lit in the grid.

use dear_imgui_rs::{Key, Ui};
use map::TagId;

use super::Bytes;
use crate::app::byte_map::{self, FindMode, Reading};
use crate::app::tag_doc::TagDoc;
use crate::app::{App, shell::LinkPage};
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::tags::keys;

/// It stops after this many.
const HITS: usize = 10_000;
const LIST: &str = "##tag-bytes-find-list";

/// What is typed can be: its row's id, its words and what it looks for.
const KINDS: [(FindMode, &str, &str, &str); 6] = [
    (FindMode::Hex, "tag-bytes-find-hex", "Bytes", "Pairs of hex digits, such as 00 00 80 3F"),
    (FindMode::Text, "tag-bytes-find-text", "Text", "Letters, as the tag stores them"),
    (FindMode::Value(Reading::F32), "tag-bytes-find-number", "A number", "A number with a fraction, in four bytes"),
    (FindMode::Value(Reading::I32), "tag-bytes-find-whole", "A whole number", "A whole number, in four bytes"),
    (FindMode::Value(Reading::StringId), "tag-bytes-find-name", "A name", "One of the level's names, by its words"),
    (FindMode::Value(Reading::TagRef), "tag-bytes-find-tag", "A tag", "A tag by its class and path, or none"),
];

/// What is looked for, and where it was found.
#[derive(Default)]
pub(super) struct Find {
    text: String,
    /// Which of [`KINDS`] it is.
    kind: usize,
    hits: Vec<usize>,
    /// How long each is.
    len: usize,
    /// What the hits are of: the tag, its edits, the kind and the text.
    made: Option<(TagId, u64, usize, String)>,
    /// How many there are, or why nothing was looked for.
    pub(super) said: Option<String>,
    /// Return took the keyboard from the box: give it back.
    back: bool,
}

impl Find {
    /// Whether byte `at` is in something found.
    pub(super) fn has(&self, at: u32) -> bool {
        let at = at as usize;
        let n = self.hits.partition_point(|h| *h <= at);
        n > 0 && at - self.hits[n - 1] < self.len
    }
}

impl Bytes {
    /// Look again when what is typed or the tag has changed. Whether it was
    /// what is typed.
    fn seek(&mut self, doc: &TagDoc, id: TagId) -> bool {
        let find = &mut self.find;
        let now = (id, doc.rev(), find.kind, find.text.clone());
        if find.made.as_ref() == Some(&now) {
            return false;
        }
        let typed = find.made.as_ref().is_none_or(|was| (was.2, &was.3) != (now.2, &now.3));
        find.made = Some(now);
        find.hits.clear();
        find.said = None;
        if find.text.trim().is_empty() {
            return false;
        }
        match byte_map::needle(doc, KINDS[find.kind].0, &find.text, false) {
            Err(why) => find.said = Some(format!("Not looked for yet: {why}")),
            Ok(needle) => {
                let bytes = doc.read(id, self.map.base, self.map.size).unwrap_or_default();
                find.hits = byte_map::find_all(&bytes, &needle, HITS);
                find.len = needle.len();
                find.said = Some(match find.hits.len() {
                    0 => "Not in this tag".to_owned(),
                    n => format!("{n} found"),
                });
            }
        }
        typed
    }

    /// Go to the next thing found, or the one before.
    pub(super) fn step(&mut self, forward: bool) {
        if let Some(hit) = byte_map::next_hit(&self.find.hits, self.caret.span().0 as usize, forward) {
            self.go_to_hit(hit);
        }
    }

    fn go_to_hit(&mut self, hit: usize) {
        self.pick_run(hit as u32, self.find.len as u32);
        let nth = self.find.hits.partition_point(|h| *h < hit) + 1;
        self.find.said = Some(format!("{nth} of {} found", self.find.hits.len()));
    }

    /// The box, `width` wide at the cursor.
    pub(in crate::ui::screens::tag) fn find_box(&mut self, ui: &Ui, doc: &TagDoc, id: TagId, width: f32) {
        // The form's keys are not the bytes': the box is the page's.
        if interact::find_asked(interact::Panel::Page) || std::mem::take(&mut self.find.back) {
            ui.set_keyboard_focus_here();
        }
        let (_, _, _, looks_for) = KINDS[self.find.kind];
        let tip = Tip::new("Find bytes", looks_for).key(keys::bound("find"));
        search(ui, "bytes-search", tip, "Find bytes", &mut self.find.text, width);
        // It is the one box of the bar's window.
        let typing = ui.is_window_focused() && ui.io().want_text_input();
        if self.seek(doc, id) {
            let from = self.caret.span().0 as usize;
            let hits = &self.find.hits;
            if let Some(hit) = hits.iter().find(|h| **h >= from).or(hits.first()).copied() {
                self.go_to_hit(hit);
            }
        } else if typing {
            let enter = ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter);
            self.find.back = enter;
            if enter || ui.is_key_pressed(Key::DownArrow) {
                self.step(!(enter && ui.io().key_shift()));
            } else if ui.is_key_pressed(Key::UpArrow) {
                self.step(false);
            }
        }
    }

    /// What the box looks for, and the ways about the bytes.
    pub(in crate::ui::screens::tag) fn find_menu(&mut self, ui: &Ui, app: &mut App) {
        if Tool::new("tag-bytes-find-as", Icon::Filter, "What Find bytes looks for", "Bytes, text, a number, a name or a tag").switch(self.find.kind != 0).more().show(ui) {
            menu::open_below(ui, LIST, false);
        }
        let Some(_list) = menu::popup(ui, LIST) else { return };
        menu::group(ui, "Find bytes looks for");
        for (n, (_, id, words, does)) in KINDS.into_iter().enumerate() {
            if MenuRow::new(id, words).does(does).radio(self.find.kind == n).show(ui) {
                self.find.kind = n;
            }
        }
        menu::rule(ui);
        let path = self.current().map(|i| self.map.nodes[i].path.clone()).filter(|p| !p.is_empty());
        let none = path.is_none().then_some("Pick a field first");
        if MenuRow::new("tag-path-copy", "Copy the field's path").does("Copies the path the agent API and a script name the field by").icon(Icon::Copy).off(none).show(ui) {
            interact::set_system_text(ui, &path.unwrap_or_default());
        }
        if MenuRow::new("tag-keys", "Every key\u{2026}").does("Opens the page of every key there is").key(keys::bound("help")).show(ui) {
            app.open_tool_page(LinkPage::Shortcuts);
        }
    }
}
