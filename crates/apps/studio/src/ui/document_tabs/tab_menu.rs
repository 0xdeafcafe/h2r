//! A document tab's right-click menu (docs/apps/studio/frame.md, "Pages
//! and focus"): close it or the saved tabs around it, reopen the tag tab
//! closed last, copy its tag's path or reveal it in Tags, and pin or unpin
//! a preview. Each row's key is the shortcut table's
//! (`app::shortcuts`), and a row that cannot run says why.
use std::cell::RefCell;

use dear_imgui_rs::Ui;

use crate::app::graph::Address;
use crate::app::shell::CloseBatch;
use crate::app::shortcuts::{self, Command as K};
use crate::app::{Action, App, Doc};
use crate::theme::{self, icon};
use crate::ui::controls;

/// What a row of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Close,
    Batch(CloseBatch),
    Reopen,
    CopyPath,
    Reveal,
    Pin(bool),
}

/// One row: its icon, title, key chord ("" for none), why it is off, and
/// whether a rule comes before it.
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub act: Act,
    pub icon: &'static str,
    pub title: &'static str,
    pub key: String,
    pub why: Option<String>,
    pub rule: bool,
}

thread_local! {
    /// The tag a **Reveal in Tags** asks the window to show.
    static REVEAL: RefCell<Option<Address>> = const { RefCell::new(None) };
}

/// The tag a tab menu's **Reveal in Tags** picked, once.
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
pub(super) fn rows(app: &App, doc: Doc, closable: bool, preview: bool) -> Vec<Row> {
    let row = |act, icon, title, key: String, why: Option<&str>, rule| Row { act, icon, title, key, why: why.map(str::to_owned), rule };
    let close_why = (!closable).then_some("World is pinned: File > Close scenario closes it");
    let is_tag = tag_key(app, doc).is_some();
    let no_tag = (!is_tag).then_some("This page is not a tag");
    vec![
        row(Act::Close, icon::CLOSE, "Close", shortcuts::text(K::ClosePage), close_why, false),
        row(
            Act::Batch(CloseBatch::Others),
            "",
            "Close others",
            shortcuts::text(K::CloseOthers),
            app.batch_close_off(doc, CloseBatch::Others),
            false,
        ),
        row(Act::Batch(CloseBatch::Right), "", "Close to the right", String::new(), app.batch_close_off(doc, CloseBatch::Right), false),
        row(Act::Batch(CloseBatch::Saved), "", "Close saved", String::new(), app.batch_close_off(doc, CloseBatch::Saved), false),
        row(Act::Reopen, icon::UNDO, "Reopen closed tab", shortcuts::text(K::ReopenClosed), app.reopen_off(), true),
        row(Act::CopyPath, icon::COPY, "Copy path", String::new(), no_tag, true),
        row(Act::Reveal, icon::TREE, "Reveal in Tags", String::new(), no_tag, false),
        if preview {
            row(Act::Pin(true), icon::BOOKMARK, "Pin", String::new(), None, true)
        } else {
            let why = (doc == Doc::Map).then_some("World is always kept");
            row(Act::Pin(false), icon::BOOKMARK, "Unpin", String::new(), why, true)
        },
    ]
}

/// The menu of the tab just drawn, opened against it. Whether **Close**
/// was picked (the strip closes the tab its own way).
pub(super) fn draw(ui: &Ui, app: &App, doc: Doc, closable: bool, preview: bool, actions: &mut Vec<Action>) -> bool {
    let Some(_menu) = controls::context_menu(ui, &format!("tab-{doc:?}")) else {
        return false;
    };
    let mut close = false;
    for row in rows(app, doc, closable, preview) {
        if row.rule {
            theme::menu_rule(ui, ui.content_region_avail()[0]);
        }
        let label = format!("{}##tab-menu-{:?}", row.title, row.act);
        let picked = theme::MenuEntry::new(&label).icon(row.icon).key(&row.key).why(row.why.as_deref()).show(ui);
        if !picked {
            continue;
        }
        match row.act {
            Act::Close => close = true,
            Act::Batch(batch) => actions.push(Action::CloseBatch(Some(doc), batch)),
            Act::Reopen => actions.push(Action::ReopenClosed),
            Act::CopyPath => {
                if let Some(key) = tag_key(app, doc) {
                    crate::ui::interact::set_system_text(ui, &key.to_string());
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

    /// The tab menu teaches its keys: each row whose command has a binding
    /// shows the table's chord, and the rows with none are the ones that
    /// have no command.
    #[test]
    fn the_tab_menu_shows_each_rows_binding() {
        let app = App::new();
        let rows = rows(&app, Doc::Rules, true, true);
        let key = |act| rows.iter().find(|r| r.act == act).unwrap().key.clone();
        assert_eq!(key(Act::Close), shortcuts::text(K::ClosePage));
        assert_eq!(key(Act::Batch(CloseBatch::Others)), shortcuts::text(K::CloseOthers));
        assert_eq!(key(Act::Reopen), shortcuts::text(K::ReopenClosed));
        for k in [K::ClosePage, K::CloseOthers, K::ReopenClosed] {
            assert!(!shortcuts::text(k).is_empty(), "{k:?} has a binding");
        }
        let titles: Vec<_> = rows.iter().map(|r| r.title).collect();
        assert_eq!(
            titles,
            ["Close", "Close others", "Close to the right", "Close saved", "Reopen closed tab", "Copy path", "Reveal in Tags", "Pin"]
        );
        for r in &rows {
            if let Some(why) = &r.why {
                assert!(!why.is_empty(), "{} says why it is off", r.title);
            }
        }
    }
}
