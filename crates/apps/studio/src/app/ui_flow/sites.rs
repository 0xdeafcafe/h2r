//! Where a screen's file says what a button opens: its rows, the
//! properties of a Forge page, its cards and the actions of a floating
//! menu. These are the links that can be set, one edit of the file each
//! (`Ours::edit_doc`).

use super::super::screen_kit::ui_kit::{data::ScreenDoc, screen_registry::is_sheet_screen};

/// What a property's `open:` may say that is no screen's name.
pub const PICKER: &str = "picker";
pub const KEYBOARD: &str = "keyboard";
pub const ACT: &str = "act";

/// Whether `to` is a screen's name.
pub fn screen(to: &str) -> bool {
    !matches!(to, PICKER | KEYBOARD | ACT)
}

/// An entry of a screen's file, by its id there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Site {
    Row(String),
    Prop(String),
    /// Every card that names no screen of its own.
    Cards,
    Card(String),
    Action(String),
}

impl Site {
    pub fn id(&self) -> &str {
        match self {
            Self::Row(id) | Self::Prop(id) | Self::Card(id) | Self::Action(id) => id,
            Self::Cards => "cards",
        }
    }
}

/// An entry that opens something, and what: a screen's name, or one of
/// [`PICKER`], [`KEYBOARD`] and [`ACT`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opens {
    pub site: Site,
    pub words: String,
    pub to: String,
}

/// Everything `doc` opens, in the file's order.
pub fn of(doc: &ScreenDoc) -> Vec<Opens> {
    let mut out = Vec::new();
    let mut add = |site: Site, words: &str, to: Option<&String>| {
        if let Some(to) = to {
            out.push(Opens { site, words: words.to_owned(), to: to.clone() });
        }
    };
    for (id, r) in &doc.rows {
        add(Site::Row(id.clone()), &r.text, r.open.as_ref());
    }
    for (id, p) in &doc.props {
        add(Site::Prop(id.clone()), &p.text, Some(&p.open));
    }
    if let Some(cards) = &doc.cards {
        add(Site::Cards, "A card", cards.open.as_ref());
        for (id, c) in &cards.items {
            add(Site::Card(id.clone()), &c.name, c.open.as_ref());
        }
    }
    if let Some(floating) = &doc.floating {
        for (id, a) in &floating.actions {
            // What Rust does by a name closes the menu and opens nothing.
            let does = a.act.as_ref().map(|_| ACT.to_owned());
            add(Site::Action(id.clone()), &a.text, a.open.as_ref().or(does.as_ref()));
        }
    }
    out
}

/// The entry of `doc` with this id that names a screen.
pub fn find(doc: &ScreenDoc, id: &str) -> Option<Opens> {
    of(doc).into_iter().find(|o| o.site.id() == id && screen(&o.to))
}

/// Whether `site` may open our screen `to`, or why not.
pub fn takes(site: &Site, to: &str) -> Result<(), String> {
    match site {
        Site::Prop(_) if !is_sheet_screen(to) => Err(format!("A row of a Forge page opens a Forge page, and {to} is not one")),
        _ => Ok(()),
    }
}

/// Sends the button at `site` to the screen `to`.
pub fn set(doc: &mut ScreenDoc, site: &Site, to: &str) -> Result<(), String> {
    takes(site, to)?;
    let to = to.to_owned();
    let found = match site {
        Site::Row(id) => doc.rows.get_mut(id).map(|r| r.open = Some(to)),
        Site::Prop(id) => doc.props.get_mut(id).map(|p| p.open = to),
        Site::Cards => doc.cards.as_mut().map(|c| c.open = Some(to)),
        Site::Card(id) => doc.cards.as_mut().and_then(|c| c.items.get_mut(id)).map(|c| c.open = Some(to)),
        Site::Action(id) => doc.floating.as_mut().and_then(|f| f.actions.get_mut(id)).map(|a| {
            a.open = Some(to);
            a.act = None;
        }),
    };
    found.ok_or_else(|| format!("{} has no {}", doc.screen, site.id()))
}
