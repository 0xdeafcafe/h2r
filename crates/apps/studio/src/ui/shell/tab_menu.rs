//! A document tab's right-click menu (docs/apps/studio/frame.md,
//! "Documents"): close it or the saved tabs around it, reopen the tab
//! closed last, copy its tag's path or show it in the tag library, and pin
//! or unpin it. Each row's key is the shortcut table's, and a row that
//! cannot run says why.

use std::cell::RefCell;

use dear_imgui_rs::Ui;

use crate::app::graph::Address;
use crate::app::shell::CloseBatch;
use crate::app::shortcuts::Command as K;
use crate::app::{Action, App, Doc};
use crate::ui::interact;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Bound;

/// Where the level is closed.
pub(super) const CLOSES_LEVEL: &str = if cfg!(feature = "native") { "File > Close scenario" } else { "File > Close map" };

/// What a row of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Close,
    Batch(CloseBatch),
    Reopen,
    CopyPath,
    Reveal,
    Pin(bool),
}

/// One row, and whether a rule comes before it.
struct Row {
    act: Act,
    id: &'static str,
    words: &'static str,
    does: &'static str,
    icon: Option<Icon>,
    key: Bound,
    why: Option<String>,
    rule: bool,
}

thread_local! {
    /// The tag a **Show in the tag library** asks the window to show.
    static REVEAL: RefCell<Option<Address>> = const { RefCell::new(None) };
}

/// The tag a tab's menu asked the library to show, once.
pub(crate) fn take_reveal() -> Option<Address> {
    REVEAL.with(|r| r.borrow_mut().take())
}

/// The tag key of a tag tab.
fn tag_key(app: &App, doc: Doc) -> Option<tags::repo::TagKey> {
    let Doc::Tag(id) = doc else { return None };
    let tag = app.tags.tag(id)?;
    Some(tags::repo::TagKey::new(tag.group, &tag.name))
}

/// The menu's rows for the tab of `doc`; `closable` says whether the
/// strip may close it.
fn rows(app: &App, doc: Doc, closable: bool, preview: bool) -> Vec<Row> {
    let batch = |batch| app.batch_close_off(doc, batch).map(str::to_owned);
    let no_tag = || tag_key(app, doc).is_none().then(|| "This page is not a tag".to_owned());
    let row = |act, id, words, does| Row { act, id, words, does, icon: None, key: Bound::None, why: None, rule: false };
    vec![
        Row {
            icon: Some(Icon::Close),
            key: Bound::Shell(K::ClosePage),
            why: (!closable).then(|| format!("The level stays: {CLOSES_LEVEL} closes it")),
            ..row(Act::Close, "close", "Close", "Closes the tab")
        },
        Row {
            key: Bound::Shell(K::CloseOthers),
            why: batch(CloseBatch::Others),
            ..row(Act::Batch(CloseBatch::Others), "close-others", "Close others", "Closes every other saved tab")
        },
        Row { why: batch(CloseBatch::Right), ..row(Act::Batch(CloseBatch::Right), "close-right", "Close to the right", "Closes the saved tabs after it") },
        Row { why: batch(CloseBatch::Saved), ..row(Act::Batch(CloseBatch::Saved), "close-saved", "Close saved", "Closes every tab with nothing unsaved") },
        Row {
            icon: Some(Icon::Undo),
            key: Bound::Shell(K::ReopenClosed),
            why: app.reopen_off().map(str::to_owned),
            rule: true,
            ..row(Act::Reopen, "reopen", "Reopen closed tab", "Opens the tab closed last again")
        },
        Row { icon: Some(Icon::Copy), why: no_tag(), rule: true, ..row(Act::CopyPath, "copy-path", "Copy path", "Copies the tag's class and path") },
        Row { why: no_tag(), ..row(Act::Reveal, "reveal", "Show in the tag library", "Finds it in the tree") },
        if preview {
            Row { icon: Some(Icon::Pin), rule: true, ..row(Act::Pin(true), "pin", "Pin", "Keeps the tab when another tag opens") }
        } else {
            let why = (doc == Doc::Map).then(|| "The level always stays".to_owned());
            Row { icon: Some(Icon::Pin), why, rule: true, ..row(Act::Pin(false), "pin", "Unpin", "Lets the next tag take the tab") }
        },
    ]
}

/// Draw the rows in the open menu. Whether **Close** was picked (the strip
/// closes the tab its own way).
pub(super) fn draw(ui: &Ui, app: &App, doc: Doc, closable: bool, preview: bool, actions: &mut Vec<Action>) -> bool {
    let mut close = false;
    for row in rows(app, doc, closable, preview) {
        if row.rule {
            menu::rule(ui);
        }
        let mut drawn = MenuRow::new(row.id, row.words).does(row.does).key(row.key).off(row.why.as_deref());
        if let Some(icon) = row.icon {
            drawn = drawn.icon(icon);
        }
        if !drawn.show(ui) {
            continue;
        }
        match row.act {
            Act::Close => close = true,
            Act::Batch(batch) => actions.push(Action::CloseBatch(Some(doc), batch)),
            Act::Reopen => actions.push(Action::ReopenClosed),
            Act::CopyPath => {
                if let Some(key) = tag_key(app, doc) {
                    interact::set_system_text(ui, &key.to_string());
                }
            }
            Act::Reveal => {
                if let Some(key) = tag_key(app, doc) {
                    REVEAL.with(|r| *r.borrow_mut() = Some(Address::tag(&key)));
                }
            }
            Act::Pin(pin) => actions.push(Action::PinDoc(doc, pin)),
        }
    }
    close
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tab menu teaches its keys: a row whose command has a binding
    /// shows the table's chord.
    #[test]
    fn the_tab_menu_shows_each_rows_binding() {
        let app = App::new();
        let rows = rows(&app, Doc::Rules, true, true);
        let key = |act| rows.iter().find(|r| r.act == act).unwrap().key.chord();
        for (act, command) in [(Act::Close, K::ClosePage), (Act::Batch(CloseBatch::Others), K::CloseOthers), (Act::Reopen, K::ReopenClosed)] {
            assert_eq!(key(act), Bound::Shell(command).chord());
            assert!(!key(act).is_empty(), "{act:?} has a binding");
        }
        let words: Vec<_> = rows.iter().map(|r| r.words).collect();
        assert_eq!(
            words,
            ["Close", "Close others", "Close to the right", "Close saved", "Reopen closed tab", "Copy path", "Show in the tag library", "Pin"]
        );
        for r in &rows {
            assert!(r.why.as_ref().is_none_or(|why| !why.is_empty()), "{} says why it is off", r.words);
        }
    }
}
